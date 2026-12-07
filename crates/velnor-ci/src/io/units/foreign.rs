// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::UnitFile;

const DEP_INFO_LIMIT: u64 = 1 << 20;

pub(super) fn markers(directory: &Path) -> bool {
    ["CACHEDIR.TAG", ".rustc_info.json"]
        .into_iter()
        .all(|marker| {
            fs::symlink_metadata(directory.join(marker))
                .is_ok_and(|metadata| metadata.is_file())
        })
}

pub(super) fn roots(
    target: &Path,
    candidates: Vec<PathBuf>,
    found: &[(UnitFile, PathBuf)],
    source_roots: &[PathBuf],
) -> Vec<PathBuf> {
    if source_roots.is_empty() {
        return Vec::new();
    }
    let source_roots: Vec<PathBuf> = source_roots
        .iter()
        .map(|root| super::physical(velnor_rust::normalize(root)))
        .collect();
    let mut foreign_by_sources: Vec<PathBuf> = candidates
        .into_iter()
        .filter(|candidate| foreign_sources(candidate, found, &source_roots))
        .collect();
    foreign_by_sources.sort_by_key(|directory| directory.components().count());
    let audited_fingerprints: BTreeSet<(String, String, String)> = found
        .iter()
        .filter_map(|(unit, path)| {
            (!foreign_by_sources
                .iter()
                .any(|root| path.starts_with(root)))
            .then(|| fingerprint_key(unit))
            .flatten()
        })
        .collect();
    let foreign: Vec<PathBuf> = foreign_by_sources
        .into_iter()
        .filter(|candidate| !fingerprints_match(candidate, found, &audited_fingerprints))
        .collect();
    let mut foreign = foreign;
    foreign.sort_by_key(|directory| directory.components().count());
    let mut roots = Vec::new();
    for directory in foreign {
        if directory.starts_with(target)
            && !roots
                .iter()
                .any(|root: &PathBuf| directory.starts_with(root))
        {
            roots.push(directory);
        }
    }
    roots
}

fn foreign_sources(
    candidate: &Path,
    found: &[(UnitFile, PathBuf)],
    source_roots: &[PathBuf],
) -> bool {
    let dep_info: Vec<&Path> = found
        .iter()
        .filter_map(|(unit, path)| {
            (path.starts_with(candidate) && is_dep_info(unit)).then_some(path.as_path())
        })
        .collect();
    if dep_info.is_empty() {
        return false;
    }
    dep_info.iter().all(|file| {
        let Some(paths) = read_paths(file) else {
            return false;
        };
        !paths.is_empty()
            && paths
                .iter()
                .all(|path| source_match(path, source_roots) == Some(false))
    })
}

fn is_dep_info(unit: &UnitFile) -> bool {
    matches!(unit, UnitFile::DepInfo { .. } | UnitFile::Script { .. })
}

fn read_paths(file: &Path) -> Option<Vec<String>> {
    let metadata = fs::metadata(file).ok()?;
    if metadata.len() > DEP_INFO_LIMIT {
        return None;
    }
    let text = fs::read_to_string(file).ok()?;
    Some(velnor_rust::dep_info_paths(&text))
}

fn source_match(source: &str, source_roots: &[PathBuf]) -> Option<bool> {
    let source = Path::new(source);
    if !source.is_absolute() {
        return None;
    }
    let source = super::physical(velnor_rust::normalize(source));
    Some(source_roots.iter().any(|root| source.starts_with(root)))
}

fn fingerprints_match(
    candidate: &Path,
    found: &[(UnitFile, PathBuf)],
    audited: &BTreeSet<(String, String, String)>,
) -> bool {
    found.iter().any(|(unit, path)| {
        path.starts_with(candidate)
            && fingerprint_key(unit).is_some_and(|key| audited.contains(&key))
    })
}

fn fingerprint_key(unit: &UnitFile) -> Option<(String, String, String)> {
    match unit {
        UnitFile::Fingerprint {
            package,
            hash,
            name,
            ..
        } => Some((package.clone(), hash.clone(), name.clone())),
        _ => None,
    }
}
