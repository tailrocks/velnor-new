// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::CStr;
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
use rustix::fd::AsFd;
use rustix::fd::OwnedFd;
use rustix::fs::{
    FileType, Mode, OFlags, Stat, Timespec, Timestamps, fchmod, fstat, futimens, openat,
};

use crate::error::CowError;
use crate::walk::DirWalker;

pub(super) fn finalize_file(
    dst_dir: &OwnedFd,
    name: &CStr,
    rel: &Path,
    stat: &Stat,
) -> Result<(), CowError> {
    let fd = openat(
        dst_dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .map_err(|error| CowError::io(rel, error))?;
    let opened = fstat(&fd).map_err(|error| CowError::io(rel, error))?;
    if FileType::from_raw_mode(opened.st_mode) != FileType::RegularFile {
        return Err(CowError::io(
            rel,
            io::Error::new(
                io::ErrorKind::InvalidData,
                "destination entry changed during clone",
            ),
        ));
    }
    #[cfg(target_os = "macos")]
    velnor_sys::clear_immutable_fd(fd.as_fd()).map_err(|error| CowError::io(rel, error))?;
    futimens(&fd, &timestamps(stat)).map_err(|error| CowError::io(rel, error))?;
    let mode = stat.st_mode & !0o6000;
    fchmod(&fd, Mode::from_raw_mode(mode)).map_err(|error| CowError::io(rel, error))
}

pub(super) fn finalize_dirs(
    root_fd: &OwnedFd,
    root_stat: &Stat,
    expected_root: (u64, u64),
    dst: &Path,
    dirs: &mut [super::DirMeta],
) -> Result<(), CowError> {
    dirs.sort_by_key(|meta| std::cmp::Reverse(meta.rel.components().count()));
    apply_dir_meta(root_fd, dst, root_stat, expected_root)?;
    let mut walker = DirWalker::new(root_fd, true);
    for meta in dirs.iter() {
        let fd = walker
            .open(&meta.rel)
            .map_err(|error| CowError::io(&meta.rel, error))?;
        let stat = fstat(&fd).map_err(|error| CowError::io(&meta.rel, error))?;
        if dev_ino(&stat) != meta.ident {
            return Err(CowError::io(
                &meta.rel,
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "destination directory changed during clone",
                ),
            ));
        }
        futimens(&fd, &meta.times).map_err(|error| CowError::io(&meta.rel, error))?;
        fchmod(&fd, meta.mode).map_err(|error| CowError::io(&meta.rel, error))?;
    }
    Ok(())
}

fn apply_dir_meta(
    fd: &OwnedFd,
    path: &Path,
    stat: &Stat,
    expected: (u64, u64),
) -> Result<(), CowError> {
    let opened = fstat(fd).map_err(|error| CowError::io(path, error))?;
    if dev_ino(&opened) != expected {
        return Err(CowError::io(
            path,
            io::Error::new(
                io::ErrorKind::InvalidData,
                "destination directory changed during clone",
            ),
        ));
    }
    futimens(fd, &timestamps(stat)).map_err(|error| CowError::io(path, error))?;
    let mode = stat.st_mode & !0o6000;
    fchmod(fd, Mode::from_raw_mode(mode)).map_err(|error| CowError::io(path, error))
}

pub(super) fn open_dir_at(path: &Path) -> io::Result<OwnedFd> {
    Ok(openat(
        rustix::fs::CWD,
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}

pub(super) fn open_source_file(dir: &OwnedFd, name: &CStr, stat: &Stat) -> io::Result<OwnedFd> {
    let fd = openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    verify_regular_identity(&fd, stat)?;
    Ok(fd)
}

pub(super) fn verify_regular_identity(fd: &OwnedFd, expected: &Stat) -> io::Result<()> {
    let opened = fstat(fd)?;
    let same_type = FileType::from_raw_mode(opened.st_mode) == FileType::RegularFile;
    if same_type && dev_ino(&opened) == dev_ino(expected) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "source entry changed during clone",
        ))
    }
}

pub(super) fn dev_ino(stat: &Stat) -> (u64, u64) {
    #[cfg(target_os = "linux")]
    let dev = stat.st_dev;
    #[cfg(not(target_os = "linux"))]
    let dev = u64::try_from(stat.st_dev).unwrap_or(0);
    (dev, stat.st_ino)
}

pub(super) fn is_dot(name: &CStr) -> bool {
    matches!(name.to_bytes(), b"." | b"..")
}

pub(super) fn join_rel(rel: &Path, name: &CStr) -> PathBuf {
    let mut joined = rel.to_path_buf();
    joined.push(std::ffi::OsStr::from_bytes(name.to_bytes()));
    joined
}

pub(super) fn timestamps(stat: &Stat) -> Timestamps {
    let atime = Timespec {
        tv_sec: narrow(stat.st_atime),
        tv_nsec: narrow(stat.st_atime_nsec),
    };
    let mtime = Timespec {
        tv_sec: narrow(stat.st_mtime),
        tv_nsec: narrow(stat.st_mtime_nsec),
    };
    Timestamps {
        last_access: atime,
        last_modification: mtime,
    }
}

fn narrow(value: impl Into<i128>) -> i64 {
    i64::try_from(value.into()).unwrap_or(0)
}

pub(super) fn copy_file(
    src_dir: &OwnedFd,
    dst_dir: &OwnedFd,
    name: &CStr,
    rel: &Path,
    stat: &Stat,
) -> Result<(), CowError> {
    let src = open_source_file(src_dir, name, stat).map_err(|error| CowError::io(rel, error))?;
    let dst = openat(
        dst_dir,
        name,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )
    .map_err(|error| CowError::io(rel, error))?;
    let mut reader = File::from(src);
    let mut writer = File::from(dst);
    io::copy(&mut reader, &mut writer).map_err(|error| CowError::io(rel, error))?;
    Ok(())
}
