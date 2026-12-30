// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};

use rustix::fs::{AtFlags, Mode, OFlags, mkdirat, openat, readlinkat, unlinkat};
use rustix::io::Errno;

use super::anchor::remaining_path;
use super::{JobRoots, PathError, Root, Slot};
use crate::broker::safe_fs::{SEARCH_DIRECTORY, is_regular_mode, uninterrupted};

const LINK_LIMIT: usize = 40;
const CREATE_LIMIT: usize = 64;
const ANCESTOR_LIMIT: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Last {
    Slot,
    Target,
    Directory,
    File,
}

pub(super) enum Reached {
    Slot(Slot),
    Directory(OwnedFd, PathBuf),
    File(File),
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Step {
    Name(OsString),
    Parent,
}

fn file_flags() -> OFlags {
    OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC
}

fn io_error(at: &Path, error: Errno) -> PathError {
    PathError::Io {
        path: at.to_path_buf(),
        source: error.into(),
    }
}

fn steps_of(path: &Path) -> Vec<Step> {
    path.components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(Step::Name(name.to_owned())),
            Component::ParentDir => Some(Step::Parent),
            Component::CurDir | Component::RootDir | Component::Prefix(_) => None,
        })
        .collect()
}

pub(super) struct Cursor {
    pub(super) handle: OwnedFd,
    root_handle: OwnedFd,
    root_real: PathBuf,
    pub(super) ancestors: Vec<OwnedFd>,
    pub(super) real: PathBuf,
    pub(super) queue: VecDeque<Step>,
    pub(super) linked: usize,
    created: HashSet<PathBuf>,
}

impl Cursor {
    pub(super) fn at_root(
        root: &Root,
        asked: &Path,
        queue: VecDeque<Step>,
        linked: usize,
    ) -> Result<Self, PathError> {
        let duplicate = || {
            root.handle.try_clone().map_err(|source| PathError::Io {
                path: asked.to_path_buf(),
                source,
            })
        };
        let handle = duplicate()?;
        let root_handle = duplicate()?;
        Ok(Self {
            handle,
            root_handle,
            root_real: root.real.clone(),
            ancestors: Vec::new(),
            real: root.real.clone(),
            queue,
            linked,
            created: HashSet::new(),
        })
    }

    fn prepend(&mut self, steps: Vec<Step>) {
        let count = steps.len();
        for step in steps.into_iter().rev() {
            self.queue.push_front(step);
        }
        self.linked += count;
    }

    fn finish(self, asked: &Path, last: Last) -> Result<Reached, PathError> {
        match last {
            Last::Slot | Last::Target => Ok(Reached::Slot(Slot {
                parent: self.handle,
                name: OsString::from("."),
                real: self.real,
            })),
            Last::Directory => Ok(Reached::Directory(self.handle, self.real)),
            Last::File => Err(PathError::NotRegular {
                path: asked.to_path_buf(),
            }),
        }
    }
}

enum FollowOutcome {
    Done(Reached),
    Follow(Cursor, PathBuf),
}

fn open_regular_file(opened: OwnedFd, at: PathBuf) -> Result<Reached, PathError> {
    let stat = rustix::fs::fstat(&opened).map_err(|e| io_error(&at, e))?;
    if !is_regular_mode(stat.st_mode) {
        return Err(PathError::NotRegular { path: at });
    }
    Ok(Reached::File(File::from(opened)))
}

impl JobRoots {
    fn climb(&self, path: &Path, mut cursor: Cursor) -> Result<Cursor, PathError> {
        let left = cursor.real.clone();
        let at_root = left == cursor.root_real;
        let name = left.file_name().map(OsStr::to_owned);
        cursor.real.pop();
        let parent = match cursor.ancestors.pop() {
            Some(parent) => parent,
            None if at_root => return self.reenter(path, cursor),
            None => self.reopen_parent(path, &cursor)?,
        };
        if cursor.created.remove(&left)
            && let Some(name) = name
        {
            let _ = unlinkat(&parent, name, AtFlags::REMOVEDIR);
        }
        cursor.handle = parent;
        Ok(cursor)
    }

    fn reopen_parent(&self, asked: &Path, cursor: &Cursor) -> Result<OwnedFd, PathError> {
        let relative = cursor
            .real
            .strip_prefix(&cursor.root_real)
            .map_err(|_| self.outside(asked, cursor.real.clone()))?;
        let mut current = cursor
            .root_handle
            .try_clone()
            .map_err(|source| PathError::Io {
                path: cursor.root_real.clone(),
                source,
            })?;
        let mut reached = cursor.root_real.clone();
        for component in relative.components() {
            let Component::Normal(name) = component else {
                return Err(self.outside(asked, reached));
            };
            reached.push(name);
            current =
                match uninterrupted(|| openat(&current, name, SEARCH_DIRECTORY, Mode::empty())) {
                    Ok(opened) => opened,
                    Err(Errno::NOENT | Errno::LOOP | Errno::NOTDIR | Errno::MLINK) => {
                        return Err(self.outside(asked, reached));
                    }
                    Err(error) => return Err(io_error(&reached, error)),
                };
        }
        Ok(current)
    }

    fn read_non_dir(
        cursor: Cursor,
        asked: &Path,
        name: OsString,
        at: PathBuf,
        last: Last,
        final_step: bool,
    ) -> Result<FollowOutcome, PathError> {
        match readlinkat(&cursor.handle, &name, Vec::new()) {
            Ok(target) => Ok(FollowOutcome::Follow(
                cursor,
                PathBuf::from(OsString::from_vec(target.into_bytes())),
            )),
            Err(Errno::INVAL) if final_step && last == Last::Target => {
                Ok(FollowOutcome::Done(Reached::Slot(Slot {
                    parent: cursor.handle,
                    name,
                    real: at,
                })))
            }
            Err(Errno::INVAL) if final_step && last == Last::File => {
                Err(PathError::NotRegular { path: at })
            }
            Err(Errno::INVAL) => Err(PathError::NotDirectory {
                path: asked.to_path_buf(),
                at,
            }),
            Err(error) => Err(io_error(&at, error)),
        }
    }

    fn redirect(
        &self,
        asked: &Path,
        mut cursor: Cursor,
        target: &Path,
        links: &mut usize,
    ) -> Result<Cursor, PathError> {
        *links += 1;
        if *links > LINK_LIMIT {
            return Err(PathError::Links {
                path: asked.to_path_buf(),
            });
        }
        if target.is_absolute() {
            let tail = cursor.queue;
            let mut next = self.cursor(asked, target)?;
            let target_len = next.queue.len();
            next.queue.extend(tail);
            next.linked = target_len.saturating_add(cursor.linked);
            return Ok(next);
        }
        cursor.prepend(steps_of(target));
        Ok(cursor)
    }

    fn check_climb(
        &self,
        asked: &Path,
        at: &Path,
        queue: &VecDeque<Step>,
    ) -> Result<(), PathError> {
        if !queue.contains(&Step::Parent) {
            return Ok(());
        }
        let mut cur = at.to_path_buf();
        let mut pending = queue.clone();
        while let Some(step) = pending.pop_front() {
            match step {
                Step::Name(name) => cur.push(name),
                Step::Parent => {
                    cur.pop();
                    if self.anchor(&cur).is_some() {
                        continue;
                    }
                    while pending.front() == Some(&Step::Parent) {
                        pending.pop_front();
                        cur.pop();
                    }
                    while self.anchor(&cur).is_none() && self.is_root_ancestor(&cur) {
                        let Some(Step::Name(name)) = pending.pop_front() else {
                            break;
                        };
                        cur.push(name);
                    }
                    if self.anchor(&cur).is_none() {
                        return Err(self.outside(asked, remaining_path(&cur, &pending)));
                    }
                }
            }
        }
        Ok(())
    }

    fn create_dir(
        cursor: &mut Cursor,
        name: OsString,
        at: &Path,
        retries: &mut usize,
    ) -> Result<(), PathError> {
        *retries += 1;
        if *retries > CREATE_LIMIT {
            return Err(io_error(at, Errno::LOOP));
        }
        match mkdirat(&cursor.handle, &name, Mode::from_bits_truncate(0o777)) {
            Ok(()) => {
                cursor.created.insert(at.to_path_buf());
                cursor.queue.push_front(Step::Name(name));
                Ok(())
            }
            Err(Errno::EXIST) => {
                cursor.queue.push_front(Step::Name(name));
                Ok(())
            }
            Err(error) => Err(io_error(at, error)),
        }
    }

    pub(super) fn reach(
        &self,
        path: &Path,
        create: bool,
        last: Last,
    ) -> Result<Option<Reached>, PathError> {
        let mut cursor = self.cursor(path, path)?;
        let mut links = 0;
        let mut retries = 0;
        loop {
            let Some(step) = cursor.queue.pop_front() else {
                return Ok(Some(cursor.finish(path, last)?));
            };
            let behind_link = cursor.linked > 0;
            cursor.linked = cursor.linked.saturating_sub(1);
            let Step::Name(name) = step else {
                cursor = self.climb(path, cursor)?;
                continue;
            };
            let at = cursor.real.join(&name);
            let final_step = cursor.queue.is_empty();
            if final_step && last == Last::Slot {
                return Ok(Some(Reached::Slot(Slot {
                    parent: cursor.handle,
                    name,
                    real: at,
                })));
            }
            let wants_file = final_step && last == Last::File;
            #[cfg(feature = "test-support")]
            super::seam::before_component(&at);
            let flags = if wants_file {
                file_flags()
            } else {
                SEARCH_DIRECTORY
            };
            match uninterrupted(|| openat(&cursor.handle, &name, flags, Mode::empty())) {
                Ok(opened) if wants_file => return Ok(Some(open_regular_file(opened, at)?)),
                Ok(_) if final_step && last == Last::Target => {
                    return Ok(Some(Reached::Slot(Slot {
                        parent: cursor.handle,
                        name,
                        real: at,
                    })));
                }
                Ok(opened) => {
                    retries = 0;
                    let previous = std::mem::replace(&mut cursor.handle, opened);
                    if cursor.ancestors.len() == ANCESTOR_LIMIT {
                        let _ = cursor.ancestors.remove(0);
                    }
                    cursor.ancestors.push(previous);
                    cursor.real = at;
                }
                Err(Errno::NOENT) if create && behind_link => {
                    return Err(PathError::BehindLink {
                        path: path.to_path_buf(),
                        at,
                    });
                }
                Err(Errno::NOENT)
                    if create && !wants_file && cursor.queue.front() == Some(&Step::Parent) =>
                {
                    cursor.queue.pop_front();
                }
                Err(Errno::NOENT) if create && !wants_file => {
                    self.check_climb(path, &at, &cursor.queue)?;
                    Self::create_dir(&mut cursor, name, &at, &mut retries)?;
                }
                Err(Errno::NOENT) => {
                    self.check_climb(path, &at, &cursor.queue)?;
                    return Ok(None);
                }
                Err(Errno::LOOP | Errno::NOTDIR | Errno::MLINK) => {
                    match Self::read_non_dir(cursor, path, name, at, last, final_step)? {
                        FollowOutcome::Done(reached) => return Ok(Some(reached)),
                        FollowOutcome::Follow(next, target) => {
                            cursor = self.redirect(path, next, &target, &mut links)?;
                        }
                    }
                }
                Err(error) => return Err(io_error(&at, error)),
            }
        }
    }
}
