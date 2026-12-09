// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use velnor_model::RepoPath;
use velnor_rust::{NestedTargetDirFault, Reason};

use super::UnitFile;
use crate::error::CiError;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::io) struct NestedPath(PathBuf);

impl NestedPath {
    pub(in crate::io) fn contains(&self, path: &Path) -> bool {
        path.starts_with(&self.0)
    }

    pub(in crate::io) fn label(&self) -> String {
        self.0.display().to_string()
    }
}

pub(super) fn roots(
    target: &Path,
    declared: &[RepoPath],
    found: &[(UnitFile, PathBuf)],
) -> Result<Vec<NestedPath>, CiError> {
    let profiles = profile_directories(target, found);
    let mut roots = BTreeSet::new();
    for entry in declared {
        let Some(path) = walk(target, entry)? else {
            continue;
        };
        if profiles.iter().any(|profile| path.starts_with(profile)) {
            return Err(CiError::new(
                Reason::InvalidNestedTargetDir {
                    value: entry.to_string(),
                    fault: NestedTargetDirFault::Profile,
                }
                .to_string(),
            ));
        }
        roots.insert(path);
    }
    let mut ordered: Vec<PathBuf> = roots.into_iter().collect();
    ordered.sort_by_key(|path| path.components().count());
    let mut kept: Vec<PathBuf> = Vec::new();
    for path in ordered {
        if !kept.iter().any(|parent| path.starts_with(parent)) {
            kept.push(path);
        }
    }
    Ok(kept.into_iter().map(NestedPath).collect())
}

fn walk(target: &Path, entry: &RepoPath) -> Result<Option<PathBuf>, CiError> {
    let parts: Vec<&str> = entry.as_str().split('/').collect();
    let mut current = target.to_path_buf();
    for (index, part) in parts.iter().enumerate() {
        current.push(part);
        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(CiError::new(format!(
                    "cannot inspect declared nested target directory {}: {error}",
                    current.display()
                )));
            }
        };
        if metadata.is_dir() {
            continue;
        }
        if index + 1 == parts.len() {
            return Err(CiError::new(
                Reason::InvalidNestedTargetDir {
                    value: entry.to_string(),
                    fault: NestedTargetDirFault::NotDirectory,
                }
                .to_string(),
            ));
        }
        return Err(CiError::new(format!(
            "declared nested target directory {entry} passes through {}, which is a symlink or not a directory; it must be an existing directory and not a symlink",
            current.display()
        )));
    }
    Ok(Some(current))
}

fn profile_directories(target: &Path, found: &[(UnitFile, PathBuf)]) -> BTreeSet<PathBuf> {
    found
        .iter()
        .filter_map(|(unit, path)| configuration(unit, path, target))
        .filter(|configuration| !configuration.is_empty())
        .map(|configuration| target.join(configuration))
        .collect()
}

fn configuration(unit: &UnitFile, path: &Path, target: &Path) -> Option<String> {
    match unit {
        UnitFile::Fingerprint { configuration, .. }
        | UnitFile::DepInfo { configuration, .. }
        | UnitFile::BuildOutput { configuration, .. } => Some(configuration.clone()),
        UnitFile::Script { .. } => script_configuration(path, target),
        UnitFile::Directory { .. } | UnitFile::ForeignTargetRoot(_) => None,
    }
}

fn script_configuration(path: &Path, target: &Path) -> Option<String> {
    let relative = path.strip_prefix(target).ok()?;
    let parts: Vec<&OsStr> = relative.iter().collect();
    let build = parts
        .iter()
        .rposition(|part| part.to_str() == Some("build"))?;
    if build == 0 {
        return None;
    }
    parts[..build]
        .iter()
        .map(|part| part.to_str())
        .collect::<Option<Vec<_>>>()
        .map(|parts| parts.join("/"))
}
