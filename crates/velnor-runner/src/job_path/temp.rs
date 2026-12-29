// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::path::{Path, PathBuf};

use rustix::fs::{
    AtFlags, FileType, Mode, OFlags, RawMode, fchmod, fstat, mkdirat, openat, unlinkat,
};
use rustix::io::Errno;

use crate::broker::safe_fs::SEARCH_DIRECTORY;

const PRIVATE_DIR_MODE: RawMode = 0o700;
const PRIVATE_FILE_MODE: RawMode = 0o600;

#[derive(Debug)]
pub(crate) struct PinnedDir {
    handle: OwnedFd,
}

fn private_file(handle: &OwnedFd, name: &OsStr, flags: OFlags) -> io::Result<File> {
    let fd = openat(handle, name, flags, Mode::from_raw_mode(PRIVATE_FILE_MODE))?;
    fchmod(&fd, Mode::from_raw_mode(PRIVATE_FILE_MODE))?;
    Ok(File::from(fd))
}

fn set_private_mode(handle: &OwnedFd) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        let path = PathBuf::from(format!("/proc/self/fd/{}", handle.as_raw_fd()));
        rustix::fs::chmodat(
            rustix::fs::CWD,
            path,
            Mode::from_raw_mode(PRIVATE_DIR_MODE),
            AtFlags::empty(),
        )?;
    }
    #[cfg(not(target_os = "linux"))]
    fchmod(handle, Mode::from_raw_mode(PRIVATE_DIR_MODE))?;
    Ok(())
}

impl PinnedDir {
    pub(crate) fn new(handle: OwnedFd) -> Self {
        Self { handle }
    }

    pub(crate) fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            handle: self.handle.try_clone()?,
        })
    }

    pub(crate) fn as_fd(&self) -> BorrowedFd<'_> {
        self.handle.as_fd()
    }

    fn open_created(&self, name: &str) -> io::Result<Self> {
        let readable = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let child = match openat(&self.handle, name, SEARCH_DIRECTORY, Mode::empty()) {
            Ok(child) => child,
            Err(Errno::ACCESS) => match openat(&self.handle, name, readable, Mode::empty()) {
                Ok(child) => child,
                Err(Errno::ACCESS) => {
                    #[cfg(target_os = "linux")]
                    {
                        return Err(Errno::ACCESS.into());
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        rustix::fs::chmodat(
                            &self.handle,
                            name,
                            Mode::from_raw_mode(PRIVATE_DIR_MODE),
                            AtFlags::SYMLINK_NOFOLLOW,
                        )?;
                        openat(&self.handle, name, SEARCH_DIRECTORY, Mode::empty())?
                    }
                }
                Err(error) => return Err(error.into()),
            },
            Err(error) => return Err(error.into()),
        };
        #[cfg(target_os = "linux")]
        {
            let path = PathBuf::from(format!("/proc/self/fd/{}", child.as_raw_fd()));
            rustix::fs::chmodat(
                rustix::fs::CWD,
                path,
                Mode::from_raw_mode(PRIVATE_DIR_MODE),
                AtFlags::empty(),
            )?;
        }
        #[cfg(not(target_os = "linux"))]
        fchmod(&child, Mode::from_raw_mode(PRIVATE_DIR_MODE))?;
        Ok(Self::new(child))
    }

    pub(crate) fn open_child(&self, name: &str, create: bool) -> io::Result<Self> {
        if create {
            match mkdirat(&self.handle, name, Mode::from_raw_mode(PRIVATE_DIR_MODE)) {
                Ok(()) => return self.open_created(name),
                Err(Errno::EXIST) => {}
                Err(error) => return Err(error.into()),
            }
        }
        openat(&self.handle, name, SEARCH_DIRECTORY, Mode::empty())
            .map(Self::new)
            .map_err(Into::into)
    }

    pub(crate) fn create_private_child(&self, name: &str) -> io::Result<Self> {
        mkdirat(&self.handle, name, Mode::from_raw_mode(PRIVATE_DIR_MODE))?;
        #[cfg(not(target_os = "linux"))]
        rustix::fs::chmodat(
            &self.handle,
            name,
            Mode::from_raw_mode(PRIVATE_DIR_MODE),
            AtFlags::SYMLINK_NOFOLLOW,
        )?;
        let handle = openat(&self.handle, name, SEARCH_DIRECTORY, Mode::empty())?;
        let metadata = fstat(&handle)?;
        if FileType::from_raw_mode(metadata.st_mode) != FileType::Directory {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a private child is not a directory",
            ));
        }
        set_private_mode(&handle)?;
        Ok(Self::new(handle))
    }

    pub(crate) fn create_unique(&self, name: &OsStr) -> io::Result<File> {
        private_file(
            &self.handle,
            name,
            OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        )
    }

    pub(crate) fn create_replacing(&self, name: &OsStr) -> io::Result<File> {
        private_file(
            &self.handle,
            name,
            OFlags::WRONLY | OFlags::CREATE | OFlags::TRUNC | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        )
    }

    pub(crate) fn open_read(&self, name: &OsStr) -> io::Result<File> {
        openat(
            &self.handle,
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map(File::from)
        .map_err(Into::into)
    }

    pub(crate) fn unlink(&self, name: &OsStr) -> io::Result<()> {
        match unlinkat(&self.handle, name, AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) fn into_handle(self) -> OwnedFd {
        self.handle
    }
}

#[derive(Debug)]
pub(crate) struct PinnedTemp {
    dir: PinnedDir,
    shown: PathBuf,
    control: PinnedDir,
    control_shown: PathBuf,
}

impl PinnedTemp {
    pub(crate) fn new(
        handle: OwnedFd,
        shown: PathBuf,
        control: PinnedDir,
        control_shown: PathBuf,
    ) -> Self {
        Self {
            dir: PinnedDir::new(handle),
            shown,
            control,
            control_shown,
        }
    }

    pub(crate) fn dir(&self) -> &PinnedDir {
        &self.dir
    }

    pub(crate) fn shown(&self) -> &Path {
        &self.shown
    }

    pub(crate) fn control_dir(&self) -> &PinnedDir {
        &self.control
    }

    pub(crate) fn control_shown(&self) -> &Path {
        &self.control_shown
    }

    pub(crate) fn path(&self, name: &OsStr) -> PathBuf {
        self.shown.join(name)
    }

    pub(crate) fn write_unique_readonly(&self, name: &str, contents: &[u8]) -> io::Result<File> {
        let mut writer = self.dir.create_unique(OsStr::new(name))?;
        writer.write_all(contents)?;
        writer.flush()?;
        writer.seek(SeekFrom::Start(0))?;
        #[cfg(target_os = "linux")]
        let path = PathBuf::from(format!("/proc/self/fd/{}", writer.as_raw_fd()));
        #[cfg(not(target_os = "linux"))]
        let path = PathBuf::from(format!("/dev/fd/{}", writer.as_raw_fd()));
        let reader = File::open(path)?;
        drop(writer);
        Ok(reader)
    }

    pub(crate) fn remove(&self, name: &str) -> io::Result<()> {
        self.dir.unlink(OsStr::new(name))
    }

    pub(crate) fn into_handle(self) -> OwnedFd {
        self.dir.into_handle()
    }
}
