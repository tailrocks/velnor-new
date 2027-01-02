// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::CString;
use std::fs::Permissions;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use rustix::fd::OwnedFd;
use rustix::fs::{AtFlags, Dir, FileType, statat, unlinkat};

use super::fsutil::{is_dot, join_rel, open_dir_at};
use crate::error::CowError;
use crate::walk::DirWalker;

enum Work {
    Enter(PathBuf),
    RemoveDir(PathBuf),
}

pub(super) fn cleanup_tree(dst: &Path) -> Result<(), CowError> {
    match std::fs::set_permissions(dst, Permissions::from_mode(0o700)) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(CowError::io(dst, error)),
    }
    let root_fd = open_dir_at(dst).map_err(|error| CowError::io(dst, error))?;
    let mut walker = DirWalker::new(&root_fd, true);
    let mut stack = vec![Work::Enter(PathBuf::new())];
    while let Some(work) = stack.pop() {
        match work {
            Work::Enter(rel) => enter_dir(dst, &mut walker, rel, &mut stack)?,
            Work::RemoveDir(rel) => remove_dir(&mut walker, dst, &rel)?,
        }
    }
    drop(walker);
    drop(root_fd);
    std::fs::remove_dir(dst).map_err(|error| CowError::io(dst, error))
}

fn enter_dir(
    dst: &Path,
    walker: &mut DirWalker<'_>,
    rel: PathBuf,
    stack: &mut Vec<Work>,
) -> Result<(), CowError> {
    if !rel.as_os_str().is_empty() {
        relax_dir(&dst.join(&rel), &rel)?;
    }
    let dir_fd = walker
        .open(&rel)
        .map_err(|error| CowError::io(&rel, error))?;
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
            remove_entry(dst, &dir_fd, name, child, &stat, &mut subdirs)?;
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
    dst: &Path,
    dir_fd: &OwnedFd,
    name: &std::ffi::CStr,
    child: PathBuf,
    stat: &rustix::fs::Stat,
    subdirs: &mut Vec<PathBuf>,
) -> Result<(), CowError> {
    if FileType::from_raw_mode(stat.st_mode) == FileType::Directory {
        subdirs.push(child);
        return Ok(());
    }
    clear_immutable(&dst.join(&child), &child)?;
    unlinkat(dir_fd, name, AtFlags::empty()).map_err(|error| CowError::io(&child, error))
}

fn remove_dir(walker: &mut DirWalker<'_>, dst: &Path, rel: &Path) -> Result<(), CowError> {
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
    let parent_fd = walker
        .open(parent)
        .map_err(|error| CowError::io(rel, error))?;
    clear_immutable(&dst.join(rel), rel)?;
    unlinkat(&parent_fd, name.as_c_str(), AtFlags::REMOVEDIR)
        .map_err(|error| CowError::io(rel, error))
}

fn relax_dir(full: &Path, rel: &Path) -> Result<(), CowError> {
    clear_immutable(full, rel)?;
    std::fs::set_permissions(full, Permissions::from_mode(0o700))
        .map_err(|error| CowError::io(rel, error))
}

#[cfg(target_os = "macos")]
pub(super) fn clear_immutable(full: &Path, rel: &Path) -> Result<(), CowError> {
    let path = CString::new(full.as_os_str().as_bytes()).map_err(|_| {
        CowError::io(
            rel,
            io::Error::new(io::ErrorKind::InvalidInput, "interior NUL"),
        )
    })?;
    velnor_sys::clear_immutable_path(&path).map_err(|error| CowError::io(rel, error))
}

#[cfg(not(target_os = "macos"))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "shares call sites with the macOS implementation that returns errors"
)]
pub(super) fn clear_immutable(_full: &Path, _rel: &Path) -> Result<(), CowError> {
    Ok(())
}
