// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::{CStr, CString, OsStr};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use rustix::fd::OwnedFd;
use rustix::fs::{AtFlags, CWD, Mode, OFlags, fstat, mkdirat, openat, unlinkat};
use rustix::io::Errno;

use super::fsutil::dev_ino;
use crate::error::CowError;

pub(super) struct Destination {
    pub(super) parent_fd: OwnedFd,
    pub(super) name: CString,
    pub(super) ident: (u64, u64),
    pub(super) display: PathBuf,
}

pub(super) struct Created {
    pub(super) destination: Destination,
    pub(super) root_fd: OwnedFd,
}

pub(super) fn create(path: &Path, display: &Path) -> Result<Created, CowError> {
    let Some((parent, name)) = split(path) else {
        let original = CowError::io(
            display,
            io::Error::other("destination directory could not be pinned"),
        );
        return match mkdirat(CWD, path, Mode::RWXU) {
            Ok(()) => match unlinkat(CWD, path, AtFlags::REMOVEDIR) {
                Ok(()) => Err(original),
                Err(error) => Err(CowError::CleanupFailed {
                    original: Box::new(original),
                    cleanup: Box::new(CowError::io(display, error)),
                }),
            },
            Err(Errno::EXIST) => Err(CowError::DestinationExists {
                path: display.to_path_buf(),
            }),
            Err(error) => Err(CowError::io(display, error)),
        };
    };
    let name = CString::new(name.as_bytes()).map_err(|_| {
        CowError::io(
            display,
            io::Error::new(io::ErrorKind::InvalidInput, "interior NUL"),
        )
    })?;
    let parent_fd = open_parent(parent, display)?;
    mkdirat(&parent_fd, name.as_c_str(), Mode::RWXU).map_err(|error| match error {
        Errno::EXIST => CowError::DestinationExists {
            path: display.to_path_buf(),
        },
        other => CowError::io(display, other),
    })?;
    let root_fd = match openat(
        &parent_fd,
        name.as_c_str(),
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(fd) => fd,
        Err(error) => {
            return Err(remove_created(
                &parent_fd,
                &name,
                display,
                CowError::io(display, error),
            ));
        }
    };
    let stat = match fstat(&root_fd) {
        Ok(stat) => stat,
        Err(error) => {
            return Err(remove_created(
                &parent_fd,
                &name,
                display,
                CowError::io(display, error),
            ));
        }
    };
    Ok(Created {
        destination: Destination {
            parent_fd,
            name,
            ident: dev_ino(&stat),
            display: display.to_path_buf(),
        },
        root_fd,
    })
}

fn open_parent(parent: &Path, display: &Path) -> Result<OwnedFd, CowError> {
    #[cfg(target_os = "linux")]
    let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
    #[cfg(target_os = "macos")]
    let flags = OFlags::from_bits_retain(OFlags::DIRECTORY.bits() | 0x4000_0000) | OFlags::CLOEXEC;
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    openat(CWD, parent, flags, Mode::empty()).map_err(|error| CowError::io(display, error))
}

fn split(path: &Path) -> Option<(&Path, &OsStr)> {
    let name = path.file_name()?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Some((parent, name))
}

fn remove_created(parent: &OwnedFd, name: &CStr, display: &Path, original: CowError) -> CowError {
    match unlinkat(parent, name, AtFlags::REMOVEDIR) {
        Ok(()) => original,
        Err(error) => CowError::CleanupFailed {
            original: Box::new(original),
            cleanup: Box::new(CowError::io(display, error)),
        },
    }
}
