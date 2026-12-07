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
    found: &[(UnitFile, PathBuf)],
) -> Result<Vec<PathBuf>, CiError> {
    let profiles = profile_directories(target, found);
    let mut roots = BTreeSet::new();
    for entry in declared {
        let path = target.join(entry.as_str());
        if profiles
            .iter()
            .any(|profile| path.starts_with(profile))
        {
            return Err(CiError::new(
                Reason::InvalidNestedTargetDir {
                    value: entry.to_string(),
                    fault: NestedTargetDirFault::Profile,
                }
                .to_string(),
            ));
        }
        if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_dir()) {
            roots.insert(path);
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

fn profile_directories(target: &Path, found: &[(UnitFile, PathBuf)]) -> BTreeSet<PathBuf> {
    found
        .iter()
        .filter_map(|(unit, path)| configuration(unit, path, target))
        .filter(|configuration| (1..=2).contains(&Path::new(configuration).components().count()))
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
    let build = parts.iter().position(|part| part.to_str() == Some("build"))?;
    (build > 0)
        .then(|| parts[..build].iter().map(|part| part.to_str()).collect::<Option<Vec<_>>>())
        .flatten()
        .map(|parts| parts.join("/"))
}
