// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use super::reach::{Cursor, Step};
use super::{JobRoots, PathError, Root, lexical};

pub(super) fn remaining_path(base: &Path, queue: &VecDeque<Step>) -> PathBuf {
    let mut joined = base.to_path_buf();
    for step in queue {
        match step {
            Step::Name(name) => joined.push(name),
            Step::Parent => joined.push(".."),
        }
    }
    lexical(&joined)
}

impl JobRoots {
    pub(super) fn anchor(&self, path: &Path) -> Option<(&Root, VecDeque<Step>)> {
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
                        .components()
                        .filter_map(|component| match component {
                            Component::Normal(name) => Some(Step::Name(name.to_owned())),
                            Component::ParentDir => Some(Step::Parent),
                            Component::CurDir | Component::RootDir | Component::Prefix(_) => None,
                        })
                        .collect();
                    best = Some((root, depth, tail));
                }
            }
        }
        best.map(|(root, _, rest)| (root, rest))
    }

    pub(super) fn is_root_ancestor(&self, path: &Path) -> bool {
        self.roots
            .iter()
            .flat_map(|root| &root.spellings)
            .any(|spelling| spelling != path && spelling.starts_with(path))
    }

    pub(super) fn outside(&self, asked: &Path, reached: PathBuf) -> PathError {
        PathError::Outside {
            path: asked.to_path_buf(),
            reached,
            roots: self.listing(),
        }
    }

    pub(super) fn cursor(&self, asked: &Path, at: &Path) -> Result<Cursor, PathError> {
        if !at.is_absolute() {
            return Err(self.outside(asked, lexical(at)));
        }
        let Some((root, queue)) = self.anchor(at) else {
            return Err(self.outside(asked, lexical(at)));
        };
        Cursor::at_root(root, asked, queue, 0)
    }

    pub(super) fn reenter(&self, asked: &Path, mut cursor: Cursor) -> Result<Cursor, PathError> {
        let mut at = cursor.real;
        loop {
            if let Some((root, mut tail)) = self.anchor(&at) {
                let linked = if cursor.linked > 0 {
                    tail.len().saturating_add(cursor.linked)
                } else {
                    0
                };
                tail.extend(cursor.queue);
                return Cursor::at_root(root, asked, tail, linked);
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

    pub(super) fn split_names(
        &self,
        asked: &Path,
        at: &Path,
    ) -> Result<(PathBuf, VecDeque<OsString>), PathError> {
        let cursor = self.cursor(asked, at)?;
        let queue = cursor
            .queue
            .into_iter()
            .map(|step| match step {
                Step::Name(name) => name,
                Step::Parent => OsString::from(".."),
            })
            .collect();
        Ok((cursor.real, queue))
    }

    pub(super) fn reenter_names(
        &self,
        asked: &Path,
        mut at: PathBuf,
        queue: &mut VecDeque<OsString>,
    ) -> Result<PathBuf, PathError> {
        loop {
            if let Some((root, tail)) = self.anchor(&at) {
                for step in tail.into_iter().rev() {
                    match step {
                        Step::Name(name) => queue.push_front(name),
                        Step::Parent => queue.push_front(OsString::from("..")),
                    }
                }
                return Ok(root.real.clone());
            }
            if queue.front().is_some_and(|part| part == "..") {
                queue.pop_front();
                at.pop();
                continue;
            }
            if self.is_root_ancestor(&at)
                && let Some(name) = queue.pop_front()
            {
                at.push(name);
                continue;
            }
            let mut joined = at;
            for part in queue.iter() {
                joined.push(part);
            }
            return Err(self.outside(asked, lexical(&joined)));
        }
    }
}
