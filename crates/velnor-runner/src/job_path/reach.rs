// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use rustix::fs::{Mode, OFlags, mkdirat, openat, readlinkat};
use rustix::io::Errno;

use super::{JobRoots, PathError, Root, Slot, lexical};
use crate::broker::safe_fs::{SEARCH_DIRECTORY, is_regular_mode, uninterrupted};

const LINK_LIMIT: usize = 40;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Last {
    Slot,
    Directory,
    File,
}

pub(super) enum Reached {
    Slot(Slot),
    Directory(OwnedFd, PathBuf),
    File(File),
}

fn file_flags() -> OFlags {
    OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC
}

struct Cursor {
    handle: OwnedFd,
    real: PathBuf,
    queue: VecDeque<OsString>,
    linked: usize,
}

impl JobRoots {
    fn anchor(&self, path: &Path) -> Option<(&Root, VecDeque<OsString>)> {
        let mut best: Option<(&Root, usize, VecDeque<OsString>)> = None;
        if !path.is_absolute() {
            return None;
        }
        for root in &self.roots {
            for spelling in &root.spellings {
                let Ok(rest) = path.strip_prefix(spelling) else {
                    continue;
                };
                let depth = spelling.components().count();
                if best.as_ref().is_none_or(|(_, deepest, _)| depth > *deepest) {
                    best = Some((root, depth, rest.iter().map(OsStr::to_owned).collect()));
                }
            }
        }
        best.map(|(root, _, rest)| (root, rest))
    }

    fn cursor(&self, asked: &Path, at: PathBuf) -> Result<Cursor, PathError> {
        let (root, queue) = self.anchor(&at).ok_or_else(|| PathError::Outside {
            path: asked.to_path_buf(),
            reached: at.clone(),
            roots: self.listing(),
        })?;
        let handle = root.handle.try_clone().map_err(|source| PathError::Io {
            path: asked.to_path_buf(),
            source,
        })?;
        Ok(Cursor {
            handle,
            real: root.real.clone(),
            queue,
            linked: 0,
        })
    }

    pub(super) fn reach(
        &self,
        path: &Path,
        create: bool,
        last: Last,
    ) -> Result<Option<Reached>, PathError> {
        let io = |at: &Path, error: Errno| PathError::Io {
            path: at.to_path_buf(),
            source: error.into(),
        };
        let mut cursor = self.cursor(path, lexical(path))?;
        let mut links = 0;
        loop {
            let Some(name) = cursor.queue.pop_front() else {
                return Ok(Some(match last {
                    Last::Slot => Reached::Slot(Slot {
                        parent: cursor.handle,
                        name: OsString::from("."),
                    }),
                    Last::Directory => Reached::Directory(cursor.handle, cursor.real),
                    Last::File => {
                        return Err(PathError::NotRegular {
                            path: path.to_path_buf(),
                        });
                    }
                }));
            };
            let behind_link = cursor.linked > 0;
            cursor.linked = cursor.linked.saturating_sub(1);
            let at = cursor.real.join(&name);
            let final_step = cursor.queue.is_empty();
            if final_step && last == Last::Slot {
                return Ok(Some(Reached::Slot(Slot {
                    parent: cursor.handle,
                    name,
                })));
            }
            let wants_file = final_step && last == Last::File;
            #[cfg(test)]
            super::tests::before_component(&at);
            let flags = if wants_file {
                file_flags()
            } else {
                SEARCH_DIRECTORY
            };
            match uninterrupted(|| openat(&cursor.handle, &name, flags, Mode::empty())) {
                Ok(opened) if wants_file => {
                    let stat = rustix::fs::fstat(&opened).map_err(|error| io(&at, error))?;
                    if !is_regular_mode(stat.st_mode) {
                        return Err(PathError::NotRegular { path: at });
                    }
                    return Ok(Some(Reached::File(File::from(opened))));
                }
                Ok(opened) => {
                    cursor.handle = opened;
                    cursor.real = at;
                }
                Err(Errno::NOENT) if create && behind_link => {
                    return Err(PathError::BehindLink {
                        path: path.to_path_buf(),
                        at,
                    });
                }
                Err(Errno::NOENT) if create && !wants_file => {
                    match mkdirat(&cursor.handle, &name, Mode::from_bits_truncate(0o777)) {
                        Ok(()) | Err(Errno::EXIST) => cursor.queue.push_front(name),
                        Err(error) => return Err(io(&at, error)),
                    }
                }
                Err(Errno::NOENT) => return Ok(None),
                Err(Errno::LOOP | Errno::NOTDIR | Errno::MLINK) => {
                    let target = match readlinkat(&cursor.handle, &name, Vec::new()) {
                        Ok(target) => PathBuf::from(OsString::from_vec(target.into_bytes())),
                        Err(Errno::INVAL) if wants_file => {
                            return Err(PathError::NotRegular { path: at });
                        }
                        Err(Errno::INVAL) => {
                            return Err(PathError::NotDirectory {
                                path: path.to_path_buf(),
                                at,
                            });
                        }
                        Err(error) => return Err(io(&at, error)),
                    };
                    links += 1;
                    if links > LINK_LIMIT {
                        return Err(PathError::Links {
                            path: path.to_path_buf(),
                        });
                    }
                    let rest = cursor.queue.len();
                    let mut next = lexical(&cursor.real.join(target));
                    next.extend(&cursor.queue);
                    cursor = self.cursor(path, next)?;
                    cursor.linked = cursor.queue.len().saturating_sub(rest);
                }
                Err(error) => return Err(io(&at, error)),
            }
        }
    }
}
