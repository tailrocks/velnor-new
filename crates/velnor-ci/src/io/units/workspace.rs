// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use velnor_model::RepoPath;

use super::{UnitFile, Workspace, built, directory_limit, scan};
use crate::error::CiError;

#[derive(Deserialize)]
pub(super) struct Printed {
    workspace_root: PathBuf,
    target_directory: PathBuf,
    build_directory: Option<PathBuf>,
}

pub(in crate::io) fn unchecked_unit_files(
    target: &Path,
    nested_target_dirs: &[RepoPath],
    target_triples: &[String],
) -> Result<Vec<(UnitFile, PathBuf)>, CiError> {
    Ok(scan(
        target,
        directory_limit()?,
        None,
        nested_target_dirs,
        target_triples,
    )?
    .found)
}

pub(in crate::io) struct Roots {
    resolved: Vec<[PathBuf; 2]>,
    nested_target_dirs: Vec<RepoPath>,
    target_triples: Vec<String>,
}

impl Roots {
    pub(in crate::io) fn new(
        workspaces: &[Workspace],
        nested_target_dirs: &[RepoPath],
        target_triples: &[String],
    ) -> Self {
        Self {
            resolved: workspaces
                .iter()
                .map(|workspace| {
                    [&workspace.target_directory, &workspace.build_directory]
                        .map(|directory| physical(directory.clone()))
                })
                .collect(),
            nested_target_dirs: nested_target_dirs.to_vec(),
            target_triples: target_triples.to_vec(),
        }
    }

    pub(in crate::io) fn scan(
        &self,
        directory: &Path,
        checked: bool,
    ) -> Result<Vec<(UnitFile, PathBuf)>, CiError> {
        if checked {
            self.unit_files(directory)
        } else {
            unchecked_unit_files(
                directory,
                self.declarations(directory),
                &self.target_triples,
            )
        }
    }

    pub(in crate::io) fn unit_files(
        &self,
        directory: &Path,
    ) -> Result<Vec<(UnitFile, PathBuf)>, CiError> {
        let wanted = physical(directory.to_path_buf());
        let touching: Vec<&[PathBuf; 2]> = self
            .resolved
            .iter()
            .filter(|resolved| resolved.contains(&wanted))
            .collect();
        let plain = !touching.is_empty()
            && touching
                .iter()
                .all(|resolved| resolved.iter().all(|path| *path == wanted));
        if plain {
            return super::unit_files_with_nested_targets(
                directory,
                self.declarations(directory),
                &self.target_triples,
            );
        }
        unchecked_unit_files(
            directory,
            self.declarations(directory),
            &self.target_triples,
        )
    }

    fn declarations(&self, directory: &Path) -> &[RepoPath] {
        let wanted = physical(directory.to_path_buf());
        let target = self.resolved.iter().any(|resolved| {
            resolved[0] == wanted
                && self
                    .resolved
                    .iter()
                    .filter(|candidate| candidate.contains(&wanted))
                    .all(|candidate| candidate[0] == wanted)
        });
        if target {
            &self.nested_target_dirs
        } else {
            &[]
        }
    }
}

fn inside(outer: &Path, inner: &Path) -> Option<PathBuf> {
    physical(inner.to_path_buf())
        .strip_prefix(physical(outer.to_path_buf()))
        .ok()
        .map(|relative| outer.join(relative))
}

struct Apart {
    found: Vec<(UnitFile, PathBuf)>,
    built: bool,
}

fn apart(
    target: &Path,
    build: &Path,
    nested_target_dirs: &[RepoPath],
    target_triples: &[String],
) -> Result<Apart, CiError> {
    let limit = directory_limit()?;
    let in_target = scan(
        target,
        limit,
        inside(target, build).as_deref(),
        nested_target_dirs,
        target_triples,
    )?;
    let in_build = scan(
        build,
        limit,
        inside(build, target).as_deref(),
        &[],
        target_triples,
    )?;
    let (target_built, build_built) = (in_target.built, in_build.built);
    let mut found = in_build.found;
    found.extend(in_target.found.into_iter().filter(|(unit, _)| {
        matches!(
            unit,
            UnitFile::Directory { .. }
                | UnitFile::ForeignTargetRoot
                | UnitFile::ForeignTargetDepInfo
        )
    }));
    Ok(Apart {
        found,
        built: target_built || build_built,
    })
}

pub(in crate::io) fn unit_files_apart(
    target: &Path,
    build: &Path,
    nested_target_dirs: &[RepoPath],
    target_triples: &[String],
) -> Result<Vec<(UnitFile, PathBuf)>, CiError> {
    if same(target, build) {
        return super::unit_files_with_nested_targets(target, nested_target_dirs, target_triples);
    }
    let Apart { found, built } = apart(target, build, nested_target_dirs, target_triples)?;
    built::refuse_without_units(build, built, &found)?;
    Ok(found)
}

pub(in crate::io) fn physical(path: PathBuf) -> PathBuf {
    fs::canonicalize(&path).unwrap_or(path)
}

fn same(left: &Path, right: &Path) -> bool {
    left == right || physical(left.to_path_buf()) == physical(right.to_path_buf())
}

impl From<Printed> for Workspace {
    fn from(printed: Printed) -> Self {
        let build_directory = printed
            .build_directory
            .unwrap_or_else(|| printed.target_directory.clone());
        Self {
            shared_build: same(&build_directory, &printed.target_directory),
            build_directory,
            root: printed.workspace_root,
            target_directory: printed.target_directory,
        }
    }
}

impl Workspace {
    pub(in crate::io) fn shares_build_directory(&self) -> bool {
        self.shared_build
    }

    pub(in crate::io) fn same_directories(&self, other: &Self) -> bool {
        self.root == other.root
            && same(&self.target_directory, &other.target_directory)
            && same(&self.build_directory, &other.build_directory)
    }

    pub(in crate::io) fn directories(&self) -> Vec<PathBuf> {
        let mut directories = vec![self.target_directory.clone()];
        if !self.shares_build_directory() {
            directories.push(self.build_directory.clone());
        }
        directories
    }
}

impl Workspace {
    pub(in crate::io) fn build_units(
        &self,
        workspaces: &[Workspace],
        nested_target_dirs: &[RepoPath],
        target_triples: &[String],
    ) -> Result<Vec<(UnitFile, PathBuf)>, CiError> {
        if self.shares_build_directory() {
            return Roots::new(workspaces, nested_target_dirs, target_triples)
                .unit_files(&self.build_directory);
        }
        Ok(apart(
            &self.target_directory,
            &self.build_directory,
            nested_target_dirs,
            target_triples,
        )?
        .found)
    }
}
