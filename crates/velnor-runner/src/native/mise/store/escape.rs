// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::HashMap;
use std::ffi::{CString, OsStr, OsString};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, openat, readlinkat, statat};
use rustix::io::Errno;

use self::resolve::{Cursor, Reached, Resolver};
use crate::exec::ExecError;

mod resolve;

const MAX_DEPTH: usize = 128;
const FRAME_FD_LIMIT: usize = 8;

fn dir_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC
}

fn read_failed(path: &Path) -> impl FnOnce(Errno) -> ExecError + '_ {
    move |errno| ExecError::io(format!("read {}", path.display()), errno.into())
}

fn escapes(link: &Path) -> ExecError {
    ExecError::Invalid(format!(
        "mise policy: {} leads out of the job's tools store; refusing to install through it",
        link.display()
    ))
}

fn too_deep(path: &Path) -> ExecError {
    ExecError::Invalid(format!(
        "mise policy: {} exceeds the maximum directory depth ({MAX_DEPTH}); refusing to scan",
        path.display()
    ))
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<(), ExecError> {
    if cancelled.load(Ordering::Relaxed) {
        Err(ExecError::Cancelled)
    } else {
        Ok(())
    }
}

struct Frame {
    parts: Vec<OsString>,
    directory: Option<OwnedFd>,
    children: Vec<CString>,
}

struct Entries {
    children: Vec<CString>,
    links: Vec<(OsString, PathBuf)>,
}

fn read_entries(
    dir_path: &Path,
    parts: &[OsString],
    directory: &OwnedFd,
    cancelled: &AtomicBool,
) -> Result<Entries, ExecError> {
    check_cancelled(cancelled)?;
    let mut children = Vec::new();
    let mut links = Vec::new();
    for entry in Dir::read_from(directory).map_err(read_failed(dir_path))? {
        check_cancelled(cancelled)?;
        let entry = entry.map_err(read_failed(dir_path))?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let os_name = OsStr::from_bytes(name.to_bytes());
        let entry_path = dir_path.join(os_name);
        let kind = match entry.file_type() {
            FileType::Unknown => statat(directory, name, AtFlags::SYMLINK_NOFOLLOW)
                .map(|stat| FileType::from_raw_mode(stat.st_mode))
                .map_err(read_failed(&entry_path))?,
            known => known,
        };
        match kind {
            FileType::Directory => {
                if parts.len() >= MAX_DEPTH {
                    return Err(too_deep(&entry_path));
                }
                children.push(name.to_owned());
            }
            FileType::Symlink => links.push((os_name.to_os_string(), entry_path)),
            _ => {}
        }
    }
    Ok(Entries { children, links })
}

fn open_frame_dir(
    root: &OwnedFd,
    base: &Path,
    parts: &[OsString],
    child_path: &Path,
    cancelled: &AtomicBool,
) -> Result<OwnedFd, ExecError> {
    check_cancelled(cancelled)?;
    let mut current = root
        .try_clone()
        .map_err(|source| ExecError::io(format!("duplicate {}", base.display()), source))?;
    let mut reached = base.to_path_buf();
    for part in parts {
        check_cancelled(cancelled)?;
        reached.push(part);
        current = match openat(&current, part.as_os_str(), dir_flags(), Mode::empty()) {
            Ok(next) => next,
            Err(Errno::NOENT | Errno::LOOP | Errno::NOTDIR) => return Err(escapes(child_path)),
            Err(errno) => return Err(read_failed(&reached)(errno)),
        };
    }
    Ok(current)
}

fn evict_oldest(frames: &mut [Frame]) {
    let open_count = frames
        .iter()
        .filter(|frame| frame.directory.is_some())
        .count();
    if open_count < FRAME_FD_LIMIT {
        return;
    }
    if let Some(frame) = frames.iter_mut().find(|frame| frame.directory.is_some()) {
        frame.directory = None;
    }
}

fn walk_tree(
    base: &Path,
    base_fd: &OwnedFd,
    cancelled: &AtomicBool,
    mut visit: impl FnMut(&[OsString], &OwnedFd, Vec<(OsString, PathBuf)>) -> Result<(), ExecError>,
) -> Result<(), ExecError> {
    let Entries {
        children: initial,
        links,
    } = read_entries(base, &[], base_fd, cancelled)?;
    visit(&[], base_fd, links)?;
    if initial.is_empty() {
        return Ok(());
    }
    let cloned = base_fd
        .try_clone()
        .map_err(|source| ExecError::io(format!("duplicate {}", base.display()), source))?;
    let mut frames = vec![Frame {
        parts: Vec::new(),
        directory: Some(cloned),
        children: initial,
    }];
    while let Some(top) = frames.last_mut() {
        check_cancelled(cancelled)?;
        let Some(child_name) = top.children.pop() else {
            frames.pop();
            continue;
        };
        let mut child_parts = top.parts.clone();
        child_parts.push(OsString::from_vec(child_name.as_bytes().to_vec()));
        let mut child_path = base.to_path_buf();
        child_path.extend(&child_parts);
        let parent_fd = match top.directory.as_ref() {
            Some(fd) => fd,
            None => top.directory.insert(open_frame_dir(
                base_fd,
                base,
                &top.parts,
                &child_path,
                cancelled,
            )?),
        };
        let child_fd = match openat(parent_fd, child_name.as_c_str(), dir_flags(), Mode::empty()) {
            Ok(fd) => fd,
            Err(Errno::LOOP | Errno::NOTDIR) => return Err(escapes(&child_path)),
            Err(errno) => return Err(read_failed(&child_path)(errno)),
        };
        let Entries {
            children: next_children,
            links,
        } = read_entries(&child_path, &child_parts, &child_fd, cancelled)?;
        visit(&child_parts, &child_fd, links)?;
        if !next_children.is_empty() {
            evict_oldest(&mut frames);
            frames.push(Frame {
                parts: child_parts,
                directory: Some(child_fd),
                children: next_children,
            });
        }
    }
    Ok(())
}

pub(super) fn refuse_escapes(
    roots: &[PathBuf],
    descriptors: &[OwnedFd],
    canonical: &[PathBuf],
    cancelled: &AtomicBool,
) -> Result<(), ExecError> {
    let mut known: HashMap<PathBuf, (Reached, usize)> = HashMap::new();
    let mut reopens = 0;
    for (root, base_fd) in descriptors.iter().enumerate() {
        walk_tree(
            &roots[root],
            base_fd,
            cancelled,
            |parts, directory, links| {
                for (name, link_path) in links {
                    let mut resolver = Resolver::new(
                        roots,
                        descriptors,
                        canonical,
                        &link_path,
                        &mut known,
                        &mut reopens,
                        cancelled,
                    );
                    let from = Cursor::new(root, parts.to_vec());
                    resolver.through(from, directory, &name, link_path.clone())?;
                }
                Ok(())
            },
        )?;
    }
    Ok(())
}

fn not_a_shim(path: &Path) -> ExecError {
    ExecError::Invalid(format!(
        "mise policy: {} is not a symlink to the mise binary; refusing to keep it in the shims directory",
        path.display()
    ))
}

pub(super) fn refuse_shims_escapes(
    shims: &Path,
    shims_fd: &OwnedFd,
    allowed_binaries: &[PathBuf],
    cancelled: &AtomicBool,
) -> Result<(), ExecError> {
    walk_tree(shims, shims_fd, cancelled, |parts, directory, links| {
        for (name, link_path) in links {
            check_cancelled(cancelled)?;
            if !parts.is_empty() {
                return Err(escapes(&link_path));
            }
            let raw = readlinkat(directory, &name, Vec::new()).map_err(read_failed(&link_path))?;
            let target = PathBuf::from(OsString::from_vec(raw.into_bytes()));
            if !allowed_binaries.contains(&target) {
                return Err(escapes(&link_path));
            }
        }
        Ok(())
    })?;
    for entry in Dir::read_from(shims_fd).map_err(read_failed(shims))? {
        check_cancelled(cancelled)?;
        let entry = entry.map_err(read_failed(shims))?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let os_name = OsStr::from_bytes(name.to_bytes());
        let path = shims.join(os_name);
        let kind = match entry.file_type() {
            FileType::Unknown => statat(shims_fd, name, AtFlags::SYMLINK_NOFOLLOW)
                .map(|stat| FileType::from_raw_mode(stat.st_mode))
                .map_err(read_failed(&path))?,
            known => known,
        };
        if kind != FileType::Symlink {
            return Err(not_a_shim(&path));
        }
        let raw = readlinkat(shims_fd, name, Vec::new()).map_err(read_failed(&path))?;
        let target = PathBuf::from(OsString::from_vec(raw.into_bytes()));
        if !allowed_binaries.contains(&target) {
            return Err(escapes(&path));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
