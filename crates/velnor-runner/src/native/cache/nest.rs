// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use crate::job_path::JobRoots;
use anyhow::{Context, Result, ensure};

pub(super) enum Parent {
    Unresolved,
    Resolving,
    Ready(OwnedFd, OsString),
}

pub(super) enum Link {
    Free(OwnedFd, OsString),
    Below { outer: usize, below: Vec<OsString> },
}

type Identity = (u64, u64);

const LINK_LIMIT: usize = 40;

fn identity(path: &Path) -> Option<Identity> {
    let meta = fs::symlink_metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

fn names(path: &Path) -> impl DoubleEndedIterator<Item = OsString> + '_ {
    path.components().filter_map(|part| match part {
        Component::Normal(name) => Some(name.to_owned()),
        Component::ParentDir => Some(OsString::from("..")),
        _ => None,
    })
}

pub(super) struct Nesting {
    texts: HashMap<PathBuf, usize>,
    identities: HashMap<Identity, usize>,
}

impl Nesting {
    pub(super) fn new(declared: &[PathBuf]) -> Self {
        let mut nesting = Self {
            texts: declared.iter().cloned().zip(0..).collect(),
            identities: HashMap::new(),
        };
        for index in 0..declared.len() {
            nesting.note(declared, index);
        }
        nesting
    }

    pub(super) fn note(&mut self, declared: &[PathBuf], index: usize) {
        if let Some(here) = identity(&declared[index]) {
            self.identities.insert(here, index);
        }
    }

    fn root_at(&self, declared: &[PathBuf], here: Identity, index: usize) -> Option<usize> {
        self.identities
            .get(&here)
            .copied()
            .filter(|&outer| outer != index && identity(&declared[outer]) == Some(here))
    }

    fn outer_of(&self, path: &Path) -> Option<usize> {
        path.ancestors()
            .skip(1)
            .find_map(|ancestor| self.texts.get(ancestor).copied())
    }

    fn walk(&self, declared: &[PathBuf], index: usize) -> Result<Option<(usize, Vec<OsString>)>> {
        let path = &declared[index];
        let Some(parent) = path.parent() else {
            return Ok(None);
        };
        let mut at = PathBuf::from("/");
        let mut queue: VecDeque<OsString> = names(parent).collect();
        let mut links = 0;
        while let Some(part) = queue.pop_front() {
            if part == ".." {
                at.pop();
                continue;
            }
            let next = at.join(&part);
            let Some(here) = identity(&next) else {
                return Ok(None);
            };
            if let Some(outer) = self.root_at(declared, here, index) {
                let below: Vec<OsString> = queue.into_iter().collect();
                ensure!(
                    below.iter().all(|name| name != ".."),
                    "the declared path {} leaves another declared path through a link",
                    path.display()
                );
                return Ok(Some((outer, below)));
            }
            match fs::read_link(&next) {
                Ok(target) => {
                    links += 1;
                    ensure!(
                        links <= LINK_LIMIT,
                        "resolve {}: too many links",
                        path.display()
                    );
                    if target.is_absolute() {
                        at = PathBuf::from("/");
                    }
                    for name in names(&target).rev() {
                        queue.push_front(name);
                    }
                }
                Err(_) => at = next,
            }
        }
        Ok(None)
    }

    pub(super) fn below(
        &self,
        declared: &[PathBuf],
        index: usize,
    ) -> Result<Option<(usize, Vec<OsString>)>> {
        let path = &declared[index];
        let Some(outer) = self.outer_of(path) else {
            return self.walk(declared, index);
        };
        let below = path
            .parent()
            .and_then(|parent| parent.strip_prefix(&declared[outer]).ok())
            .context("place a declared path under another declared path")?
            .iter()
            .map(OsStr::to_owned)
            .collect();
        Ok(Some((outer, below)))
    }

    pub(super) fn resolve(
        &self,
        declared: &[PathBuf],
        index: usize,
        job: &JobRoots,
    ) -> Result<Link> {
        Ok(match self.below(declared, index)? {
            Some((outer, below)) => Link::Below { outer, below },
            None => {
                let slot = job
                    .slot(&declared[index], true)?
                    .context("open the parent of a declared path")?;
                Link::Free(slot.parent, slot.name)
            }
        })
    }
}
