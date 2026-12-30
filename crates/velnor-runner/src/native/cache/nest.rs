// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::os::fd::OwnedFd;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::job_path::{JobRoots, PathError};

pub(super) enum Parent {
    Unresolved,
    Resolving,
    Ready(OwnedFd, OsString),
}

pub(super) enum Link {
    Free(OwnedFd, OsString),
    Below { outer: usize, below: Vec<OsString> },
}

type Identity = (i128, i128);

const LINK_LIMIT: usize = 40;

fn identity(job: &JobRoots, path: &Path) -> Result<Option<Identity>, PathError> {
    Ok(job.inspect(path)?.map(|entry| entry.dev_ino))
}

fn names(path: &Path) -> impl DoubleEndedIterator<Item = OsString> + '_ {
    path.components().filter_map(|part| match part {
        Component::Normal(name) => Some(name.to_owned()),
        Component::ParentDir => Some(OsString::from("..")),
        _ => None,
    })
}

fn nested_outer(path: &Path, declared: &[PathBuf]) -> Option<usize> {
    if path.components().any(|part| part == Component::ParentDir) {
        return None;
    }
    declared
        .iter()
        .enumerate()
        .filter(|(_, outer)| {
            outer.as_path() != path
                && !outer.components().any(|part| part == Component::ParentDir)
                && path.strip_prefix(outer).is_ok_and(|rest| {
                    !rest.as_os_str().is_empty()
                        && rest
                            .components()
                            .all(|part| matches!(part, Component::Normal(_)))
                })
        })
        .max_by_key(|(_, outer)| outer.components().count())
        .map(|(index, _)| index)
}

pub(super) fn nested_replaceable(
    declared: &[PathBuf],
    index: usize,
    job: &JobRoots,
) -> Result<bool, PathError> {
    let mut inner = &declared[index];
    while let Some(outer) = nested_outer(inner, declared) {
        match job.inspect(&declared[outer]) {
            Ok(None) => return Ok(true),
            Ok(Some(entry)) => return Ok(!entry.directory),
            Err(PathError::NotDirectory { .. }) => inner = &declared[outer],
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

pub(super) struct Nesting {
    texts: HashMap<PathBuf, usize>,
    identities: HashMap<Identity, usize>,
}

impl Nesting {
    pub(super) fn new(declared: &[PathBuf], job: &JobRoots) -> Result<Self> {
        let mut nesting = Self {
            texts: declared.iter().cloned().zip(0..).collect(),
            identities: HashMap::new(),
        };
        for index in 0..declared.len() {
            nesting.note(declared, index, job)?;
        }
        Ok(nesting)
    }

    pub(super) fn note(
        &mut self,
        declared: &[PathBuf],
        index: usize,
        job: &JobRoots,
    ) -> Result<()> {
        let here = match identity(job, &declared[index]) {
            Ok(here) => here,
            Err(error) => {
                if nested_replaceable(declared, index, job)? {
                    None
                } else {
                    return Err(error.into());
                }
            }
        };
        if let Some(here) = here {
            self.identities.insert(here, index);
        }
        Ok(())
    }

    fn root_at(
        &self,
        declared: &[PathBuf],
        here: Identity,
        index: usize,
        job: &JobRoots,
    ) -> Result<Option<usize>> {
        let Some(&outer) = self.identities.get(&here) else {
            return Ok(None);
        };
        if outer != index && identity(job, &declared[outer])? == Some(here) {
            Ok(Some(outer))
        } else {
            Ok(None)
        }
    }

    fn outer_of(&self, path: &Path) -> Option<usize> {
        path.ancestors()
            .skip(1)
            .find_map(|ancestor| self.texts.get(ancestor).copied())
    }

    fn leave_outer(
        outer: &mut Option<usize>,
        outer_path: &mut PathBuf,
        anchor: &PathBuf,
        at: &Path,
    ) {
        if outer.is_some() && outer_path != anchor && !at.starts_with(&*outer_path) {
            *outer = None;
            outer_path.clone_from(anchor);
        }
    }

    fn absent(
        outer: Option<usize>,
        links: usize,
        queue: &mut VecDeque<OsString>,
        at: PathBuf,
        next: PathBuf,
    ) -> Option<PathBuf> {
        if outer.is_some() && links == 0 {
            if queue.front().is_some_and(|step| step == "..") {
                queue.pop_front();
                return Some(at);
            }
            return Some(next);
        }
        None
    }

    fn walk(
        &self,
        declared: &[PathBuf],
        index: usize,
        job: &JobRoots,
        prefix: &Path,
    ) -> Result<Option<(usize, Vec<OsString>)>> {
        let path = &declared[index];
        if let Ok((_, rest)) = job.anchor_names(path, path)
            && rest.is_empty()
        {
            return Ok(None);
        }
        let (mut at, mut queue) = job.anchor_names(path, prefix)?;
        let anchor = at.clone();
        let mut outer_path = anchor.clone();
        let mut outer = match job.inspect(&anchor)?.map(|entry| entry.dev_ino) {
            Some(here) => self.root_at(declared, here, index, job)?,
            None => None,
        };
        let mut links = 0;
        while let Some(part) = queue.pop_front() {
            if part == ".." {
                at.pop();
                at = job.step_above(path, at, &mut queue)?;
                Self::leave_outer(&mut outer, &mut outer_path, &anchor, &at);
                continue;
            }
            let next = at.join(&part);
            let Some(entry) = job.inspect(&next)? else {
                let Some(next_at) = Self::absent(outer, links, &mut queue, at, next) else {
                    return Ok(None);
                };
                at = next_at;
                continue;
            };
            if links == 0 && entry.link.is_none() && queue.front().is_some_and(|step| step == "..")
            {
                queue.pop_front();
                continue;
            }
            if let Some(found) = self.root_at(declared, entry.dev_ino, index, job)? {
                if !queue.iter().any(|step| step == "..") {
                    return Ok(Some((found, queue.into_iter().collect())));
                }
                ensure!(
                    links == 0 && entry.link.is_none(),
                    "the declared path {} leaves another declared path through a link",
                    path.display()
                );
                outer = Some(found);
                outer_path.clone_from(&next);
            }
            if let Some(target) = entry.link {
                links += 1;
                ensure!(
                    links <= LINK_LIMIT,
                    "resolve {}: too many links",
                    path.display()
                );
                if target.is_absolute() {
                    let (root, mut target_queue) = job.anchor_names(path, &target)?;
                    target_queue.extend(queue);
                    at = root;
                    queue = target_queue;
                    Self::leave_outer(&mut outer, &mut outer_path, &anchor, &at);
                } else {
                    for name in names(&target).rev() {
                        queue.push_front(name);
                    }
                }
            } else {
                at = next;
            }
        }
        let Some(outer) = outer else {
            return Ok(None);
        };
        let below = at.strip_prefix(&outer_path).map_err(|_| {
            anyhow::anyhow!(
                "the declared path {} leaves another declared path through a link",
                path.display()
            )
        })?;
        Ok(Some((outer, below.iter().map(OsStr::to_owned).collect())))
    }

    pub(super) fn below(
        &self,
        declared: &[PathBuf],
        index: usize,
        job: &JobRoots,
    ) -> Result<Option<(usize, Vec<OsString>)>> {
        let path = &declared[index];
        let has_parent = path
            .components()
            .any(|component| component == Component::ParentDir);
        if path.file_name().is_none() {
            if has_parent {
                return self.walk(declared, index, job, path);
            }
            return Ok(None);
        }
        let Some(parent) = path.parent() else {
            return Ok(None);
        };
        if has_parent {
            return self.walk(declared, index, job, parent);
        }
        let Some(outer) = self.outer_of(path) else {
            return self.walk(declared, index, job, parent);
        };
        let below = parent
            .strip_prefix(&declared[outer])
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
        Ok(
            if let Some((outer, below)) = self.below(declared, index, job)? {
                Link::Below { outer, below }
            } else {
                let slot = job
                    .slot(&declared[index], true)?
                    .context("open the parent of a declared path")?;
                Link::Free(slot.parent, slot.name)
            },
        )
    }
}
