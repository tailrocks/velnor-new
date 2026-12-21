// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

use rustix::fs::{AtFlags, FileType, Mode, openat, readlinkat, statat};
use rustix::io::Errno;

use super::{check_cancelled, dir_flags, escapes, read_failed};
use crate::exec::ExecError;

const HOPS: usize = 40;
const PUSHED_LIMIT: usize = 16;

#[derive(Clone)]
pub(super) struct Cursor {
    root: usize,
    parts: Vec<OsString>,
}

impl Cursor {
    pub(super) fn new(root: usize, parts: Vec<OsString>) -> Self {
        Self { root, parts }
    }
}

#[derive(Clone)]
pub(super) enum Reached {
    Directory(Cursor),
    Missing,
    Other,
}

enum Opened {
    Directory(OwnedFd),
    Missing,
}

struct State {
    cursor: Cursor,
    current: OwnedFd,
    pushed: VecDeque<OwnedFd>,
}

pub(super) struct Resolver<'a> {
    roots: &'a [PathBuf],
    descriptors: &'a [OwnedFd],
    canonical: &'a [PathBuf],
    link: &'a Path,
    hops: usize,
    resolved: &'a mut HashMap<PathBuf, Reached>,
    cancelled: &'a AtomicBool,
}

fn open_cursor(
    root: &OwnedFd,
    base: &Path,
    parts: &[OsString],
    link: &Path,
) -> Result<Opened, ExecError> {
    let mut current = root
        .try_clone()
        .map_err(|source| ExecError::io(format!("duplicate {}", base.display()), source))?;
    let mut reached = base.to_path_buf();
    for part in parts {
        reached.push(part);
        current = match openat(&current, part.as_os_str(), dir_flags(), Mode::empty()) {
            Ok(next) => next,
            Err(Errno::NOENT) => return Ok(Opened::Missing),
            Err(Errno::LOOP | Errno::NOTDIR) => return Err(escapes(link)),
            Err(errno) => return Err(read_failed(&reached)(errno)),
        };
    }
    Ok(Opened::Directory(current))
}

impl<'a> Resolver<'a> {
    pub(super) fn new(
        roots: &'a [PathBuf],
        descriptors: &'a [OwnedFd],
        canonical: &'a [PathBuf],
        link: &'a Path,
        resolved: &'a mut HashMap<PathBuf, Reached>,
        cancelled: &'a AtomicBool,
    ) -> Self {
        Self {
            roots,
            descriptors,
            canonical,
            link,
            hops: 0,
            resolved,
            cancelled,
        }
    }

    fn path(&self, cursor: &Cursor) -> PathBuf {
        let mut path = self.roots[cursor.root].clone();
        path.extend(&cursor.parts);
        path
    }

    fn rooted<'t>(&self, target: &'t Path) -> Option<(usize, &'t Path)> {
        self.roots
            .iter()
            .enumerate()
            .chain(self.canonical.iter().enumerate())
            .find_map(|(index, root)| target.strip_prefix(root).ok().map(|rest| (index, rest)))
    }

    fn missing(&self, rest: &[Component<'_>]) -> Result<Reached, ExecError> {
        if rest.contains(&Component::ParentDir) {
            Err(escapes(self.link))
        } else {
            Ok(Reached::Missing)
        }
    }

    fn reopen(&self, cursor: &Cursor) -> Result<Opened, ExecError> {
        open_cursor(
            &self.descriptors[cursor.root],
            &self.roots[cursor.root],
            &cursor.parts,
            self.link,
        )
    }

    fn ascend(
        &self,
        state: &mut State,
        tail: &[Component<'_>],
    ) -> Result<Option<Reached>, ExecError> {
        state.cursor.parts.pop().ok_or_else(|| escapes(self.link))?;
        if let Some(parent) = state.pushed.pop_back() {
            state.current = parent;
            return Ok(None);
        }
        match self.reopen(&state.cursor)? {
            Opened::Directory(fd) => {
                state.current = fd;
                Ok(None)
            }
            Opened::Missing => Ok(Some(self.missing(tail)?)),
        }
    }

    fn descend(
        &self,
        state: &mut State,
        name: &OsStr,
        next: &Path,
        tail: &[Component<'_>],
    ) -> Result<Option<Reached>, ExecError> {
        state.cursor.parts.push(name.to_os_string());
        if tail.is_empty() {
            return Ok(Some(Reached::Directory(state.cursor.clone())));
        }
        let next_fd = match openat(&state.current, name, dir_flags(), Mode::empty()) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(Some(self.missing(tail)?)),
            Err(Errno::LOOP | Errno::NOTDIR) => return Err(escapes(self.link)),
            Err(errno) => return Err(read_failed(next)(errno)),
        };
        if state.pushed.len() == PUSHED_LIMIT {
            state.pushed.pop_front();
        }
        state
            .pushed
            .push_back(std::mem::replace(&mut state.current, next_fd));
        Ok(None)
    }

    fn jump(
        &mut self,
        state: &mut State,
        name: &OsStr,
        next: PathBuf,
        tail: &[Component<'_>],
    ) -> Result<Option<Reached>, ExecError> {
        state.pushed.clear();
        match self.through(state.cursor.clone(), &state.current, name, next)? {
            Reached::Directory(found) => {
                state.cursor = found;
                if tail.is_empty() {
                    return Ok(Some(Reached::Directory(state.cursor.clone())));
                }
                match self.reopen(&state.cursor)? {
                    Opened::Directory(fd) => {
                        state.current = fd;
                        Ok(None)
                    }
                    Opened::Missing => Ok(Some(self.missing(tail)?)),
                }
            }
            Reached::Missing => Ok(Some(self.missing(tail)?)),
            Reached::Other => Ok(Some(Reached::Other)),
        }
    }

    fn follow(
        &mut self,
        from: Cursor,
        from_fd: &OwnedFd,
        target: &Path,
    ) -> Result<Reached, ExecError> {
        check_cancelled(self.cancelled)?;
        self.hops += 1;
        if self.hops > HOPS {
            return Err(escapes(self.link));
        }
        let (cursor, start_fd, rest) = if target.is_absolute() {
            let (root, rest) = self.rooted(target).ok_or_else(|| escapes(self.link))?;
            (Cursor::new(root, Vec::new()), &self.descriptors[root], rest)
        } else {
            (from, from_fd, target)
        };
        let parts: Vec<Component<'_>> = rest.components().collect();
        if parts.is_empty() {
            return Ok(Reached::Directory(cursor));
        }
        let current = start_fd.try_clone().map_err(|source| {
            ExecError::io(
                format!("duplicate {}", self.path(&cursor).display()),
                source,
            )
        })?;
        let mut state = State {
            cursor,
            current,
            pushed: VecDeque::new(),
        };
        for (index, component) in parts.iter().enumerate() {
            check_cancelled(self.cancelled)?;
            let tail = &parts[index + 1..];
            let name = match component {
                Component::CurDir => continue,
                Component::ParentDir => {
                    if let Some(reached) = self.ascend(&mut state, tail)? {
                        return Ok(reached);
                    }
                    continue;
                }
                Component::Normal(name) => *name,
                Component::RootDir | Component::Prefix(_) => return Err(escapes(self.link)),
            };
            let next = self.path(&state.cursor).join(name);
            let kind = match statat(&state.current, name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(stat) => FileType::from_raw_mode(stat.st_mode),
                Err(Errno::NOENT) => return self.missing(tail),
                Err(errno) => return Err(read_failed(&next)(errno)),
            };
            let done = match kind {
                FileType::Directory => self.descend(&mut state, name, &next, tail)?,
                FileType::Symlink => self.jump(&mut state, name, next, tail)?,
                _ => Some(Reached::Other),
            };
            if let Some(reached) = done {
                return Ok(reached);
            }
        }
        Ok(Reached::Directory(state.cursor))
    }

    pub(super) fn through(
        &mut self,
        from: Cursor,
        from_fd: &OwnedFd,
        name: &OsStr,
        link: PathBuf,
    ) -> Result<Reached, ExecError> {
        check_cancelled(self.cancelled)?;
        if let Some(reached) = self.resolved.get(&link) {
            return Ok(reached.clone());
        }
        let raw = readlinkat(from_fd, name, Vec::new()).map_err(read_failed(&link))?;
        let text = PathBuf::from(OsString::from_vec(raw.into_bytes()));
        let reached = self.follow(from, from_fd, &text)?;
        self.resolved.insert(link, reached.clone());
        Ok(reached)
    }
}
