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

pub(super) const HOPS: usize = 40;
const PUSHED_LIMIT: usize = 8;
pub(super) const MAX_REOPENS: usize = 4_096;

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
    current: Option<OwnedFd>,
    pushed: VecDeque<OwnedFd>,
}

pub(super) struct Resolver<'a> {
    roots: &'a [PathBuf],
    descriptors: &'a [OwnedFd],
    canonical: &'a [PathBuf],
    link: &'a Path,
    hops: usize,
    resolved: &'a mut HashMap<PathBuf, (Reached, usize)>,
    reopens: &'a mut usize,
    cancelled: &'a AtomicBool,
}

fn work_budget(link: &Path) -> ExecError {
    ExecError::Invalid(format!(
        "mise policy: {} exceeded the symlink resolution work budget; refusing to scan",
        link.display()
    ))
}

fn open_cursor(
    root: &OwnedFd,
    base: &Path,
    parts: &[OsString],
    link: &Path,
    reopens: &mut usize,
    cancelled: &AtomicBool,
) -> Result<Opened, ExecError> {
    check_cancelled(cancelled)?;
    *reopens += 1;
    if *reopens > MAX_REOPENS {
        return Err(work_budget(link));
    }
    let mut current = root
        .try_clone()
        .map_err(|source| ExecError::io(format!("duplicate {}", base.display()), source))?;
    let mut reached = base.to_path_buf();
    for part in parts {
        check_cancelled(cancelled)?;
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
        resolved: &'a mut HashMap<PathBuf, (Reached, usize)>,
        reopens: &'a mut usize,
        cancelled: &'a AtomicBool,
    ) -> Self {
        Self {
            roots,
            descriptors,
            canonical,
            link,
            hops: 0,
            resolved,
            reopens,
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

    fn reopen(&mut self, cursor: &Cursor) -> Result<Opened, ExecError> {
        open_cursor(
            &self.descriptors[cursor.root],
            &self.roots[cursor.root],
            &cursor.parts,
            self.link,
            self.reopens,
            self.cancelled,
        )
    }

    fn ascend(
        &mut self,
        state: &mut State,
        tail: &[Component<'_>],
    ) -> Result<Option<Reached>, ExecError> {
        state.cursor.parts.pop().ok_or_else(|| escapes(self.link))?;
        if let Some(parent) = state.pushed.pop_back() {
            state.current = Some(parent);
            return Ok(None);
        }
        state.current = None;
        match self.reopen(&state.cursor)? {
            Opened::Directory(fd) => {
                state.current = Some(fd);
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
        if state.pushed.len() == PUSHED_LIMIT {
            state.pushed.pop_front();
        }
        let Some(current) = state.current.as_ref() else {
            return Err(escapes(self.link));
        };
        let next_fd = match openat(current, name, dir_flags(), Mode::empty()) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(Some(self.missing(tail)?)),
            Err(Errno::LOOP | Errno::NOTDIR) => return Err(escapes(self.link)),
            Err(errno) => return Err(read_failed(next)(errno)),
        };
        if let Some(previous) = state.current.replace(next_fd) {
            state.pushed.push_back(previous);
        }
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
        let reached = if let Some((cached, height)) = self.resolved.get(&next) {
            if self.hops + *height > HOPS {
                return Err(escapes(self.link));
            }
            self.hops += *height;
            cached.clone()
        } else {
            let Some(current) = state.current.as_ref() else {
                return Err(escapes(self.link));
            };
            let raw = readlinkat(current, name, Vec::new()).map_err(read_failed(&next))?;
            let text = PathBuf::from(OsString::from_vec(raw.into_bytes()));
            state.current = None;
            let before = self.hops;
            let reached = self.follow(state.cursor.clone(), None, &text)?;
            self.resolved
                .insert(next, (reached.clone(), self.hops - before));
            reached
        };
        match reached {
            Reached::Directory(found) => {
                state.cursor = found;
                if tail.is_empty() {
                    return Ok(Some(Reached::Directory(state.cursor.clone())));
                }
                match self.reopen(&state.cursor)? {
                    Opened::Directory(fd) => {
                        state.current = Some(fd);
                        Ok(None)
                    }
                    Opened::Missing => Ok(Some(self.missing(tail)?)),
                }
            }
            Reached::Missing => Ok(Some(self.missing(tail)?)),
            Reached::Other if tail.contains(&Component::ParentDir) => Err(escapes(self.link)),
            Reached::Other => Ok(Some(Reached::Other)),
        }
    }

    fn initial_fd(
        &mut self,
        cursor: &Cursor,
        start_fd: Option<&OwnedFd>,
        parts: &[Component<'_>],
    ) -> Result<Result<OwnedFd, Reached>, ExecError> {
        match start_fd {
            Some(fd) => fd.try_clone().map(Ok).map_err(|source| {
                ExecError::io(format!("duplicate {}", self.path(cursor).display()), source)
            }),
            None => match self.reopen(cursor)? {
                Opened::Directory(fd) => Ok(Ok(fd)),
                Opened::Missing => Ok(Err(self.missing(parts)?)),
            },
        }
    }

    fn follow(
        &mut self,
        from: Cursor,
        from_fd: Option<&OwnedFd>,
        target: &Path,
    ) -> Result<Reached, ExecError> {
        check_cancelled(self.cancelled)?;
        self.hops += 1;
        if self.hops > HOPS {
            return Err(escapes(self.link));
        }
        let (cursor, start_fd, rest) = if target.is_absolute() {
            let (root, rest) = self.rooted(target).ok_or_else(|| escapes(self.link))?;
            (
                Cursor::new(root, Vec::new()),
                Some(&self.descriptors[root]),
                rest,
            )
        } else {
            (from, from_fd, target)
        };
        let parts: Vec<Component<'_>> = rest.components().collect();
        if parts.is_empty() {
            return Ok(Reached::Directory(cursor));
        }
        let current = match self.initial_fd(&cursor, start_fd, &parts)? {
            Ok(fd) => fd,
            Err(reached) => return Ok(reached),
        };
        let mut state = State {
            cursor,
            current: Some(current),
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
            let Some(current) = state.current.as_ref() else {
                return Err(escapes(self.link));
            };
            let kind = match statat(current, name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(stat) => FileType::from_raw_mode(stat.st_mode),
                Err(Errno::NOENT) => return self.missing(tail),
                Err(errno) => return Err(read_failed(&next)(errno)),
            };
            let done = match kind {
                FileType::Directory => self.descend(&mut state, name, &next, tail)?,
                FileType::Symlink => self.jump(&mut state, name, next, tail)?,
                _ => {
                    if tail.contains(&Component::ParentDir) {
                        return Err(escapes(self.link));
                    }
                    Some(Reached::Other)
                }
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
        if let Some((reached, height)) = self.resolved.get(&link) {
            if self.hops + *height > HOPS {
                return Err(escapes(self.link));
            }
            self.hops += *height;
            return Ok(reached.clone());
        }
        let raw = readlinkat(from_fd, name, Vec::new()).map_err(read_failed(&link))?;
        let text = PathBuf::from(OsString::from_vec(raw.into_bytes()));
        let before = self.hops;
        let reached = self.follow(from, Some(from_fd), &text)?;
        self.resolved
            .insert(link, (reached.clone(), self.hops - before));
        Ok(reached)
    }
}
