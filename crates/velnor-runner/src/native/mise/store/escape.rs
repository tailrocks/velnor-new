// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::HashMap;
use std::ffi::{CString, OsStr, OsString};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, openat, statat};
use rustix::io::Errno;

use self::resolve::{Cursor, Opened, Reached, Resolver, open_cursor};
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

struct Scan<'a> {
    roots: &'a [PathBuf],
    descriptors: &'a [OwnedFd],
    canonical: &'a [PathBuf],
    known: &'a mut HashMap<PathBuf, (Reached, usize)>,
    reopens: &'a mut usize,
    cancelled: &'a AtomicBool,
}

impl Scan<'_> {
    fn read_entries(
        &self,
        dir_path: &Path,
        parts: &[OsString],
        directory: &OwnedFd,
    ) -> Result<Entries, ExecError> {
        check_cancelled(self.cancelled)?;
        let mut children = Vec::new();
        let mut links = Vec::new();
        for entry in Dir::read_from(directory).map_err(read_failed(dir_path))? {
            check_cancelled(self.cancelled)?;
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

    fn directory(
        &mut self,
        root: usize,
        parts: &[OsString],
        directory: &OwnedFd,
    ) -> Result<Vec<CString>, ExecError> {
        let mut dir_path = self.roots[root].clone();
        dir_path.extend(parts);
        let Entries { children, links } = self.read_entries(&dir_path, parts, directory)?;
        for (name, link_path) in links {
            let mut resolver = Resolver::new(
                self.roots,
                self.descriptors,
                self.canonical,
                &link_path,
                self.known,
                self.reopens,
                self.cancelled,
            );
            let from = Cursor::new(root, parts.to_vec());
            resolver.through(from, directory, &name, link_path.clone())?;
        }
        Ok(children)
    }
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

pub(super) fn refuse_escapes(
    roots: &[PathBuf],
    descriptors: &[OwnedFd],
    canonical: &[PathBuf],
    cancelled: &AtomicBool,
) -> Result<(), ExecError> {
    let mut known = HashMap::new();
    let mut reopens = 0;
    let mut scan = Scan {
        roots,
        descriptors,
        canonical,
        known: &mut known,
        reopens: &mut reopens,
        cancelled,
    };
    for (root, base_fd) in descriptors.iter().enumerate() {
        let initial = scan.directory(root, &[], base_fd)?;
        if initial.is_empty() {
            continue;
        }
        let cloned = base_fd.try_clone().map_err(|source| {
            ExecError::io(format!("duplicate {}", roots[root].display()), source)
        })?;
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
            let mut child_path = roots[root].clone();
            child_path.extend(&child_parts);
            let parent_fd = match top.directory.as_ref() {
                Some(fd) => fd,
                None => match open_cursor(
                    base_fd,
                    &roots[root],
                    &top.parts,
                    &child_path,
                    scan.reopens,
                    cancelled,
                )? {
                    Opened::Directory(fd) => top.directory.insert(fd),
                    Opened::Missing => return Err(escapes(&child_path)),
                },
            };
            let child_fd =
                match openat(parent_fd, child_name.as_c_str(), dir_flags(), Mode::empty()) {
                    Ok(fd) => fd,
                    Err(Errno::LOOP | Errno::NOTDIR) => return Err(escapes(&child_path)),
                    Err(errno) => return Err(read_failed(&child_path)(errno)),
                };
            let next_children = scan.directory(root, &child_parts, &child_fd)?;
            if !next_children.is_empty() {
                evict_oldest(&mut frames);
                frames.push(Frame {
                    parts: child_parts,
                    directory: Some(child_fd),
                    children: next_children,
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
