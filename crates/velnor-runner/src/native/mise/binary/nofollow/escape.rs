// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use rustix::fs::{FileType, Mode, OFlags, fstat, openat, readlinkat};
use rustix::io::Errno;

use super::{linked, open_base};
use crate::exec::ExecError;

const HOPS: u8 = 40;

struct Proven {
    roots: HashSet<(u64, u64)>,
    inside: HashSet<(u64, u64)>,
}

fn key(stat: &rustix::fs::Stat) -> (u64, u64) {
    (stat.st_dev as u64, stat.st_ino as u64)
}

fn directory() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

fn node() -> OFlags {
    OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

impl Proven {
    fn new(roots: &[PathBuf]) -> Result<Self, ExecError> {
        let mut ids = HashSet::with_capacity(roots.len());
        for root in roots {
            let opened = open_base(root)?;
            let stat = fstat(&opened)
                .map_err(|errno| ExecError::io(format!("stat {}", root.display()), errno.into()))?;
            ids.insert(key(&stat));
        }
        Ok(Self {
            roots: ids,
            inside: HashSet::new(),
        })
    }

    fn covers(&mut self, start: &OwnedFd) -> Result<bool, ExecError> {
        let mut current = start
            .try_clone()
            .map_err(|source| ExecError::io("duplicate a mise directory".to_owned(), source))?;
        let mut climbed = Vec::new();
        for _ in 0..HOPS {
            let stat = fstat(&current)
                .map_err(|errno| ExecError::io("stat a mise directory".to_owned(), errno.into()))?;
            let id = key(&stat);
            if self.roots.contains(&id) || self.inside.contains(&id) {
                self.inside.extend(climbed);
                self.inside.insert(id);
                return Ok(true);
            }
            climbed.push(id);
            let parent = match openat(&current, "..", directory(), Mode::empty()) {
                Ok(parent) => parent,
                Err(_) => return Ok(false),
            };
            let above = fstat(&parent)
                .map_err(|errno| ExecError::io("stat a mise directory".to_owned(), errno.into()))?;
            if key(&above) == id {
                return Ok(false);
            }
            current = parent;
        }
        Ok(false)
    }
}

fn rooted<'a>(target: &'a Path, roots: &'a [PathBuf]) -> Option<(&'a Path, &'a Path)> {
    roots
        .iter()
        .filter(|root| target == *root || target.starts_with(root))
        .max_by_key(|root| root.as_os_str().len())
        .and_then(|root| {
            target
                .strip_prefix(root)
                .ok()
                .map(|rest| (root.as_path(), rest))
        })
}

enum Walk {
    At(OwnedFd),
    File,
    Missing,
}

pub(super) fn target_stays_inside(
    directory: &OwnedFd,
    symlink: &Path,
    link_text: &[u8],
    roots: &[PathBuf],
) -> Result<(), ExecError> {
    let mut proven = Proven::new(roots)?;
    let start = directory
        .try_clone()
        .map_err(|source| ExecError::io(format!("duplicate {}", symlink.display()), source))?;
    resolve(
        start,
        Path::new(OsStr::from_bytes(link_text)),
        symlink,
        roots,
        &mut proven,
        0,
    )?;
    Ok(())
}

fn resolve(
    current: OwnedFd,
    target: &Path,
    symlink: &Path,
    roots: &[PathBuf],
    proven: &mut Proven,
    hops: u8,
) -> Result<Walk, ExecError> {
    if hops == HOPS {
        return Err(linked(symlink));
    }
    if target.is_absolute() {
        let Some((root, rest)) = rooted(target, roots) else {
            return Err(linked(symlink));
        };
        return step(open_base(root)?, rest, symlink, roots, proven, hops);
    }
    step(current, target, symlink, roots, proven, hops)
}

fn finish_missing(
    parts: &[Component<'_>],
    index: usize,
    symlink: &Path,
) -> Result<Walk, ExecError> {
    if parts[index + 1..]
        .iter()
        .any(|component| matches!(component, Component::ParentDir))
    {
        Err(linked(symlink))
    } else {
        Ok(Walk::Missing)
    }
}

fn parent_inside(
    current: &OwnedFd,
    symlink: &Path,
    proven: &mut Proven,
) -> Result<OwnedFd, ExecError> {
    let parent = openat(current, "..", directory(), Mode::empty()).map_err(|_| linked(symlink))?;
    if proven.covers(&parent)? {
        Ok(parent)
    } else {
        Err(linked(symlink))
    }
}

fn step(
    mut current: OwnedFd,
    relative: &Path,
    symlink: &Path,
    roots: &[PathBuf],
    proven: &mut Proven,
    hops: u8,
) -> Result<Walk, ExecError> {
    let parts: Vec<Component<'_>> = relative.components().collect();
    let last = parts.len();
    for (index, component) in parts.iter().copied().enumerate() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => current = parent_inside(&current, symlink, proven)?,
            Component::Normal(name) => {
                current = match openat(&current, name, node(), Mode::empty()) {
                    Ok(next) => {
                        let stat = fstat(&next).map_err(|errno| {
                            ExecError::io(format!("stat {}", symlink.display()), errno.into())
                        })?;
                        if FileType::from_raw_mode(stat.st_mode) == FileType::Directory {
                            next
                        } else if index + 1 == last {
                            return Ok(Walk::File);
                        } else {
                            return Err(linked(symlink));
                        }
                    }
                    Err(Errno::LOOP) => {
                        let raw = readlinkat(&current, name, Vec::new()).map_err(|errno| {
                            ExecError::io(format!("read {}", symlink.display()), errno.into())
                        })?;
                        match resolve(
                            current.try_clone().map_err(|source| {
                                ExecError::io(format!("duplicate {}", symlink.display()), source)
                            })?,
                            Path::new(OsStr::from_bytes(raw.as_bytes())),
                            symlink,
                            roots,
                            proven,
                            hops + 1,
                        )? {
                            Walk::Missing => {
                                return finish_missing(&parts, index, symlink);
                            }
                            Walk::File if index + 1 == last => return Ok(Walk::File),
                            Walk::File => return Err(linked(symlink)),
                            Walk::At(next) => next,
                        }
                    }
                    Err(Errno::NOENT) => return finish_missing(&parts, index, symlink),
                    Err(Errno::NOTDIR) => return Err(linked(symlink)),
                    Err(errno) => {
                        return Err(ExecError::io(
                            format!("open {}", symlink.display()),
                            errno.into(),
                        ));
                    }
                };
            }
            _ => return Err(linked(symlink)),
        }
    }
    Ok(Walk::At(current))
}
