// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::{CStr, CString};
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use rustix::fd::OwnedFd;
use rustix::fs::{Mode, OFlags, Stat, Timespec, Timestamps, fchmod, futimens, openat};

use crate::error::CowError;

pub(super) fn finalize_file(
    dst_dir: &OwnedFd,
    name: &CStr,
    rel: &Path,
    stat: &Stat,
) -> Result<(), CowError> {
    let fd = openat(
        dst_dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|error| CowError::io(rel, error))?;
    futimens(&fd, &timestamps(stat)).map_err(|error| CowError::io(rel, error))?;
    fchmod(&fd, Mode::from_raw_mode(stat.st_mode)).map_err(|error| CowError::io(rel, error))
}

pub(super) fn finalize_dirs(
    dst: &Path,
    root_stat: &Stat,
    dirs: &mut [super::DirMeta],
) -> Result<(), CowError> {
    dirs.sort_by_key(|meta| std::cmp::Reverse(meta.rel.components().count()));
    let root_fd = open_dir_at(dst).map_err(|error| CowError::io(dst, error))?;
    apply_dir_meta(&root_fd, dst, root_stat)?;
    for meta in dirs.iter() {
        let fd = open_relative_dir(&root_fd, &meta.rel)
            .map_err(|error| CowError::io(&meta.rel, error))?;
        futimens(&fd, &meta.times).map_err(|error| CowError::io(&meta.rel, error))?;
        fchmod(&fd, meta.mode).map_err(|error| CowError::io(&meta.rel, error))?;
    }
    Ok(())
}

fn apply_dir_meta(fd: &OwnedFd, path: &Path, stat: &Stat) -> Result<(), CowError> {
    futimens(fd, &timestamps(stat)).map_err(|error| CowError::io(path, error))?;
    fchmod(fd, Mode::from_raw_mode(stat.st_mode)).map_err(|error| CowError::io(path, error))
}

pub(super) fn open_dir_at(path: &Path) -> io::Result<OwnedFd> {
    Ok(openat(
        rustix::fs::CWD,
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}

pub(super) fn open_dir_in(dir: &OwnedFd, name: &CStr) -> io::Result<OwnedFd> {
    Ok(openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}

fn open_relative_dir(root: &OwnedFd, rel: &Path) -> io::Result<OwnedFd> {
    let mut current = root.try_clone()?;
    for component in rel.components() {
        let Component::Normal(name) = component else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "relative directory path component",
            ));
        };
        let name = CString::new(name.as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "interior NUL"))?;
        current = open_dir_in(&current, &name)?;
    }
    Ok(current)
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
) -> Result<(), CowError> {
    let src = openat(
        src_dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|error| CowError::io(rel, error))?;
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
