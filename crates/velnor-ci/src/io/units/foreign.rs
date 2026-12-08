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

pub(super) fn roots(
    target: &Path,
    declared: &[RepoPath],
    target_triples: &[String],
    found: &[(UnitFile, PathBuf)],
) -> Result<Vec<PathBuf>, CiError> {
    let profiles = profile_directories(target, found);
    let mut roots = BTreeSet::new();
    for entry in declared {
        let path = target.join(entry.as_str());
        if profiles.iter().any(|profile| {
            path.starts_with(profile)
                || (profile.starts_with(&path)
                    && target_triple_profile(target, profile, target_triples))
        }) {
            return Err(CiError::new(
                Reason::InvalidNestedTargetDir {
                    value: entry.to_string(),
                    fault: NestedTargetDirFault::Profile,
                }
                .to_string(),
            ));
        }
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_dir() => {
                roots.insert(path);
            }
            Ok(_) => return Err(invalid_directory(entry)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(CiError::new(format!(
                    "cannot inspect declared nested target directory {}: {error}",
                    path.display()
                )));
            }
        }
    }
    let mut declared: Vec<PathBuf> = roots.into_iter().collect();
    declared.sort_by_key(|path| path.components().count());
    let mut roots = Vec::new();
    for path in declared {
        if !roots.iter().any(|parent| path.starts_with(parent)) {
            roots.push(path);
        }
    }
    Ok(roots)
}

fn target_triple_profile(target: &Path, profile: &Path, target_triples: &[String]) -> bool {
    let Ok(relative) = profile.strip_prefix(target) else {
        return false;
    };
    let mut parts = relative.iter();
    let Some(triple) = parts.next().and_then(OsStr::to_str) else {
        return false;
    };
    target_triples
        .iter()
        .any(|target| target.as_str() == triple)
        && parts.next().is_some()
        && parts.next().is_none()
}

fn invalid_directory(entry: &RepoPath) -> CiError {
    CiError::new(
        Reason::InvalidNestedTargetDir {
            value: entry.to_string(),
            fault: NestedTargetDirFault::NotDirectory,
        }
        .to_string(),
    )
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
        UnitFile::Directory { .. } | UnitFile::ForeignTargetRoot => None,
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
