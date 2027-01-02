// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::CStr;
use std::path::Path;

#[cfg(target_os = "macos")]
use rustix::fd::AsFd;
use rustix::fd::OwnedFd;
use rustix::fs::{
    AtFlags, Dir, FileType, Mode, Stat, fstat, mkdirat, readlinkat, statat, symlinkat,
};

use super::fsutil::{copy_file, dev_ino, finalize_file, is_dot, join_rel, timestamps};
use super::reflink::{self, ReflinkFailure};
use super::{CowPolicy, DirMeta, Outcome, Task, Totals};
use crate::error::CowError;

pub(super) fn process_dir(
    rel: &Path,
    src: &OwnedFd,
    dst: &OwnedFd,
    dst_root: &Path,
    policy: CowPolicy,
    totals: &mut Totals,
) -> Result<Outcome, CowError> {
    let dir = Dir::read_from(src).map_err(|error| CowError::io(rel, error))?;
    let mut children = Vec::new();
    for entry in dir {
        let entry = entry.map_err(|error| CowError::io(rel, error))?;
        let name = entry.file_name();
        if is_dot(name) {
            continue;
        }
        let child_rel = join_rel(rel, name);
        let stat = statat(src, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|error| CowError::io(&child_rel, error))?;
        match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => {
                mkdirat(dst, name, Mode::RWXU).map_err(|error| CowError::io(&child_rel, error))?;
                totals.dirs += 1;
                children.push(Task {
                    ident: Some(dev_ino(&stat)),
                    rel: child_rel,
                });
            }
            FileType::RegularFile => {
                clone_file(src, dst, name, &child_rel, &stat, policy, totals)?;
            }
            FileType::Symlink => copy_symlink(src, dst, name, &child_rel, dst_root, totals)?,
            FileType::Socket => totals.sockets_skipped += 1,
            _ => return Err(CowError::UnsupportedEntry { path: child_rel }),
        }
    }
    let stat = fstat(src).map_err(|error| CowError::io(rel, error))?;
    let created = fstat(dst).map_err(|error| CowError::io(rel, error))?;
    let dir = DirMeta {
        rel: rel.to_path_buf(),
        ident: dev_ino(&created),
        mode: Mode::from_raw_mode(stat.st_mode & !0o6000),
        times: timestamps(&stat),
    };
    Ok(Outcome { children, dir })
}

fn clone_file(
    src: &OwnedFd,
    dst: &OwnedFd,
    name: &CStr,
    rel: &Path,
    stat: &Stat,
    policy: CowPolicy,
    totals: &mut Totals,
) -> Result<(), CowError> {
    let size = stat.st_size.max(0).cast_unsigned();
    let cloned = match reflink::reflink(src, dst, name, stat) {
        Ok(()) => true,
        Err(ReflinkFailure::Unsupported { source }) => match policy {
            CowPolicy::StrictReflink => {
                return Err(CowError::ReflinkUnsupported {
                    path: rel.to_path_buf(),
                    source,
                });
            }
            CowPolicy::Fallback => {
                copy_file(src, dst, name, rel, stat)?;
                false
            }
        },
        Err(ReflinkFailure::Failed { source }) => return Err(CowError::io(rel, source)),
    };
    if cloned {
        totals.files_cloned += 1;
        totals.bytes_cloned += size;
    } else {
        totals.files_copied += 1;
        totals.bytes_copied += size;
    }
    finalize_file(dst, name, rel, stat)
}

fn copy_symlink(
    src: &OwnedFd,
    dst: &OwnedFd,
    name: &CStr,
    rel: &Path,
    dst_root: &Path,
    totals: &mut Totals,
) -> Result<(), CowError> {
    #[cfg(target_os = "macos")]
    {
        let flags = velnor_sys::CloneFlags::NOFOLLOW.union(velnor_sys::CloneFlags::NOOWNERCOPY);
        if velnor_sys::clonefileat(src.as_fd(), name, dst.as_fd(), name, flags).is_ok() {
            super::cleanup::clear_immutable(&dst_root.join(rel), rel)?;
            totals.symlinks += 1;
            return Ok(());
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = dst_root;
    let target = readlinkat(src, name, Vec::new()).map_err(|error| CowError::io(rel, error))?;
    symlinkat(target.as_c_str(), dst, name).map_err(|error| CowError::io(rel, error))?;
    totals.symlinks += 1;
    Ok(())
}
