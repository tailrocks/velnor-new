// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::{CStr, CString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
use rustix::fd::AsFd;
use rustix::fd::OwnedFd;
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, fchmod, fstat, statat, unlinkat};

use super::destination::Destination;
use super::fsutil::{dev_ino, is_dot, join_rel};
use crate::error::CowError;
use crate::walk::DirWalker;

enum Work {
    Enter(PathBuf),
    RemoveDir(PathBuf),
}

pub(super) fn cleanup_tree(destination: &Destination) -> Result<(), CowError> {
    let dst = destination.display.as_path();
    let root_fd = match rustix::fs::openat(
        &destination.parent_fd,
        destination.name.as_c_str(),
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(fd) => fd,
        Err(rustix::io::Errno::NOENT) => return Ok(()),
        Err(error) => return Err(CowError::io(dst, error)),
    };
    let opened = fstat(&root_fd).map_err(|error| CowError::io(dst, error))?;
    if dev_ino(&opened) != destination.ident {
        return Err(CowError::io(
            dst,
            io::Error::new(
                io::ErrorKind::InvalidData,
                "destination directory changed during clone",
            ),
        ));
    }
    relax_dir(&root_fd, dst)?;
    let mut walker = DirWalker::new(&root_fd, true);
    let mut stack = vec![Work::Enter(PathBuf::new())];
    while let Some(work) = stack.pop() {
        match work {
            Work::Enter(rel) => enter_dir(&mut walker, rel, &mut stack)?,
            Work::RemoveDir(rel) => remove_dir(&mut walker, &rel)?,
        }
    }
    drop(walker);
    drop(root_fd);
    remove_root(destination)
}

fn enter_dir(
    walker: &mut DirWalker<'_>,
    rel: PathBuf,
    stack: &mut Vec<Work>,
) -> Result<(), CowError> {
    let dir_fd = walker
        .open(&rel)
        .map_err(|error| CowError::io(&rel, error))?;
    if !rel.as_os_str().is_empty() {
        relax_dir(&dir_fd, &rel)?;
    }
    let mut subdirs = Vec::new();
    {
        let listing = Dir::read_from(&dir_fd).map_err(|error| CowError::io(&rel, error))?;
        for entry in listing {
            let entry = entry.map_err(|error| CowError::io(&rel, error))?;
            let name = entry.file_name();
            if is_dot(name) {
                continue;
            }
            let child = join_rel(&rel, name);
            let stat = statat(&dir_fd, name, AtFlags::SYMLINK_NOFOLLOW)
                .map_err(|error| CowError::io(&child, error))?;
            remove_entry(&dir_fd, name, child, &stat, &mut subdirs)?;
        }
    }
    if !rel.as_os_str().is_empty() {
        stack.push(Work::RemoveDir(rel));
    }
    for subdir in subdirs {
        stack.push(Work::Enter(subdir));
    }
    Ok(())
}

fn remove_entry(
    dir_fd: &OwnedFd,
    name: &CStr,
    child: PathBuf,
    stat: &rustix::fs::Stat,
    subdirs: &mut Vec<PathBuf>,
) -> Result<(), CowError> {
    if FileType::from_raw_mode(stat.st_mode) == FileType::Directory {
        subdirs.push(child);
        return Ok(());
    }
    match unlinkat(dir_fd, name, AtFlags::empty()) {
        Ok(()) => Ok(()),
        #[cfg(target_os = "macos")]
        Err(rustix::io::Errno::PERM) => {
            clear_immutable_at(dir_fd, name, &child)?;
            unlinkat(dir_fd, name, AtFlags::empty()).map_err(|error| CowError::io(&child, error))
        }
        Err(error) => Err(CowError::io(&child, error)),
    }
}

fn remove_dir(walker: &mut DirWalker<'_>, rel: &Path) -> Result<(), CowError> {
    let parent = rel.parent().unwrap_or_else(|| Path::new(""));
    let name = rel.file_name().ok_or_else(|| {
        CowError::io(
            rel,
            io::Error::new(io::ErrorKind::InvalidInput, "empty path"),
        )
    })?;
    let name = CString::new(name.as_bytes()).map_err(|_| {
        CowError::io(
            rel,
            io::Error::new(io::ErrorKind::InvalidInput, "interior NUL"),
        )
    })?;
    #[cfg(target_os = "macos")]
    clear_dir_flags(walker, rel)?;
    let parent_fd = walker
        .open(parent)
        .map_err(|error| CowError::io(rel, error))?;
    unlinkat(&parent_fd, name.as_c_str(), AtFlags::REMOVEDIR)
        .map_err(|error| CowError::io(rel, error))
}

#[cfg(target_os = "macos")]
fn clear_dir_flags(walker: &mut DirWalker<'_>, rel: &Path) -> Result<(), CowError> {
    let dir_fd = walker.open(rel).map_err(|error| CowError::io(rel, error))?;
    velnor_sys::clear_immutable_fd(dir_fd.as_fd()).map_err(|error| CowError::io(rel, error))
}

fn relax_dir(dir_fd: &OwnedFd, rel: &Path) -> Result<(), CowError> {
    #[cfg(target_os = "macos")]
    velnor_sys::clear_immutable_fd(dir_fd.as_fd()).map_err(|error| CowError::io(rel, error))?;
    fchmod(dir_fd, Mode::from_raw_mode(0o700)).map_err(|error| CowError::io(rel, error))
}

#[cfg(target_os = "macos")]
pub(super) fn clear_immutable_at(dir: &OwnedFd, name: &CStr, rel: &Path) -> Result<(), CowError> {
    let flags = OFlags::RDONLY | OFlags::SYMLINK | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let fd = rustix::fs::openat(dir, name, flags, Mode::empty())
        .map_err(|error| CowError::io(rel, error))?;
    velnor_sys::clear_immutable_fd(fd.as_fd()).map_err(|error| CowError::io(rel, error))
}

fn remove_root(destination: &Destination) -> Result<(), CowError> {
    let dst = destination.display.as_path();
    match statat(
        &destination.parent_fd,
        destination.name.as_c_str(),
        AtFlags::SYMLINK_NOFOLLOW,
    ) {
        Ok(stat) => {
            let same = FileType::from_raw_mode(stat.st_mode) == FileType::Directory
                && dev_ino(&stat) == destination.ident;
            if !same {
                return Err(CowError::io(
                    dst,
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "destination directory changed during clone",
                    ),
                ));
            }
        }
        Err(rustix::io::Errno::NOENT) => return Ok(()),
        Err(error) => return Err(CowError::io(dst, error)),
    }
    unlinkat(
        &destination.parent_fd,
        destination.name.as_c_str(),
        AtFlags::REMOVEDIR,
    )
    .map_err(|error| CowError::io(dst, error))
}
