// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};

use rustix::fs::{Mode, OFlags, mkdirat, openat, readlinkat};
use rustix::io::Errno;

use super::{JobRoots, PathError, Root, Slot, lexical};
use crate::broker::safe_fs::{SEARCH_DIRECTORY, is_regular_mode, uninterrupted};

const LINK_LIMIT: usize = 40;
const CREATE_LIMIT: usize = 64;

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
enum Step {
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

fn remaining_path(base: &Path, queue: &VecDeque<Step>) -> PathBuf {
    let mut joined = base.to_path_buf();
    for step in queue {
        match step {
            Step::Name(name) => joined.push(name),
            Step::Parent => joined.push(".."),
        }
    }
    lexical(&joined)
}

struct Cursor {
    handle: OwnedFd,
    ancestors: Vec<OwnedFd>,
    real: PathBuf,
    queue: VecDeque<Step>,
    linked: usize,
}

impl Cursor {
    fn at_root(
        root: &Root,
        asked: &Path,
        queue: VecDeque<Step>,
        linked: usize,
    ) -> Result<Self, PathError> {
        let handle = root.handle.try_clone().map_err(|source| PathError::Io {
            path: asked.to_path_buf(),
            source,
        })?;
        Ok(Self {
            handle,
            ancestors: Vec::new(),
            real: root.real.clone(),
            queue,
            linked,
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
    fn anchor(&self, path: &Path) -> Option<(&Root, VecDeque<Step>)> {
        let mut best: Option<(&Root, usize, VecDeque<Step>)> = None;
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
                    let tail = rest
                        .iter()
                        .map(|name| Step::Name(OsStr::to_owned(name)))
                        .collect();
                    best = Some((root, depth, tail));
                }
            }
        }
        best.map(|(root, _, rest)| (root, rest))
    }

    fn is_root_ancestor(&self, path: &Path) -> bool {
        self.roots
            .iter()
            .flat_map(|root| &root.spellings)
            .any(|spelling| spelling != path && spelling.starts_with(path))
    }

    fn outside(&self, asked: &Path, reached: PathBuf) -> PathError {
        PathError::Outside {
            path: asked.to_path_buf(),
            reached,
            roots: self.listing(),
        }
    }

    fn cursor(&self, asked: &Path, at: &Path) -> Result<Cursor, PathError> {
        if !at.is_absolute() {
            return Err(self.outside(asked, lexical(at)));
        }
        let mut prefix = PathBuf::new();
        let mut rest = VecDeque::new();
        for component in at.components() {
            match component {
                Component::RootDir | Component::Prefix(_) | Component::Normal(_)
                    if rest.is_empty() =>
                {
                    prefix.push(component);
                }
                Component::Normal(name) => rest.push_back(Step::Name(name.to_owned())),
                Component::ParentDir => rest.push_back(Step::Parent),
                Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
            }
        }
        let Some((root, mut queue)) = self.anchor(&prefix) else {
            return Err(self.outside(asked, lexical(at)));
        };
        queue.extend(rest);
        Cursor::at_root(root, asked, queue, 0)
    }

    fn reenter(&self, asked: &Path, mut cursor: Cursor) -> Result<Cursor, PathError> {
        let mut at = cursor.real;
        loop {
            if let Some((root, mut tail)) = self.anchor(&at) {
                tail.extend(cursor.queue);
                return Cursor::at_root(root, asked, tail, cursor.linked);
            }
            if cursor.queue.front() == Some(&Step::Parent) {
                cursor.queue.pop_front();
                cursor.linked = cursor.linked.saturating_sub(1);
                at.pop();
                continue;
            }
            if self.is_root_ancestor(&at)
                && let Some(Step::Name(name)) = cursor.queue.pop_front()
            {
                cursor.linked = cursor.linked.saturating_sub(1);
                at.push(name);
                continue;
            }
            return Err(self.outside(asked, remaining_path(&at, &cursor.queue)));
        }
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
            next.linked = target_len;
            return Ok(next);
        }
        cursor.prepend(steps_of(target));
        Ok(cursor)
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
            Ok(()) | Err(Errno::EXIST) => {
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
            let name = match step {
                Step::Parent => {
                    cursor.real.pop();
                    cursor = match cursor.ancestors.pop() {
                        Some(parent) => Cursor {
                            handle: parent,
                            ..cursor
                        },
                        None => self.reenter(path, cursor)?,
                    };
                    continue;
                }
                Step::Name(name) => name,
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
            #[cfg(test)]
            super::tests::before_component(&at);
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
                    cursor.ancestors.push(previous);
                    cursor.real = at;
                }
                Err(Errno::NOENT) if create && behind_link => {
                    return Err(PathError::BehindLink {
                        path: path.to_path_buf(),
                        at,
                    });
                }
                Err(Errno::NOENT) if create && !wants_file => {
                    Self::create_dir(&mut cursor, name, &at, &mut retries)?;
                }
                Err(Errno::NOENT) => return Ok(None),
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
