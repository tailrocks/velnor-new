// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};

use super::UnitFile;
use crate::error::CiError;

const CARGO_DIRECTORIES: [&str; 5] = ["deps", "examples", "build", "incremental", ".fingerprint"];

pub(super) fn markers(directory: &Path) -> Result<bool, CiError> {
    for marker in ["CACHEDIR.TAG", ".rustc_info.json"] {
        let path = directory.join(marker);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => return Ok(false),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => {
                return Err(CiError::new(format!("cannot read {}: {error}", path.display())));
            }
        }
    }
    Ok(true)
}

pub(super) fn profile_evidence(target: &Path, path: &Path, directory: bool) -> Option<PathBuf> {
    let relative = path.strip_prefix(target).ok()?;
    let parts: Vec<Component<'_>> = relative.components().collect();
    if directory {
        if parts.len() == 2
            && matches!(parts[1].as_os_str().to_str(), Some("debug" | "release"))
        {
            return Some(target.join(relative));
        }
        for (index, depth) in [(1, 1), (2, 2)] {
            if parts.len() == depth + 1 && parts.get(index).is_some_and(non_build_cargo_directory)
            {
                return Some(configuration_root(target, &parts, depth));
            }
        }
        return None;
    }
    if path.file_name() == Some(OsStr::new(".cargo-lock")) {
        let parent = relative.parent()?;
        return profile_root(target, parent);
    }
    let parent = relative.parent()?;
    let parent_parts: Vec<Component<'_>> = parent.components().collect();
    for (index, depth) in [(1, 1), (2, 2)] {
        if parent_parts.len() == depth + 1
            && parent_parts.get(index).is_some_and(|part| {
                matches!(part.as_os_str().to_str(), Some("deps" | "examples"))
            })
        {
            return Some(configuration_root(target, &parent_parts, depth));
        }
    }
    None
}

pub(super) fn may_be_audited(target: &Path, directory: &Path) -> bool {
    let Some(relative) = directory.strip_prefix(target).ok() else {
        return false;
    };
    let parts: Vec<Component<'_>> = relative.components().collect();
    parts.len() == 1
        || parts.len() == 2
        || [1, 2]
            .into_iter()
            .any(|index| parts.get(index).is_some_and(cargo_directory))
}

pub(super) fn build_package(target: &Path, directory: &Path) -> bool {
    let Some(relative) = directory.strip_prefix(target).ok() else {
        return false;
    };
    let parts: Vec<Component<'_>> = relative.components().collect();
    [(1, 1), (2, 2)].into_iter().any(|(index, depth)| {
        parts.len() == depth + 2
            && parts
                .get(index)
                .is_some_and(|part| part.as_os_str() == OsStr::new("build"))
    })
}

pub(super) fn roots(
    target: &Path,
    candidates: Vec<PathBuf>,
    found: &[(UnitFile, PathBuf)],
    evidence: BTreeSet<PathBuf>,
    build_packages: BTreeSet<PathBuf>,
) -> Vec<PathBuf> {
    let mut profiles = BTreeSet::from([target.join("debug"), target.join("release")]);
    profiles.extend(evidence);
    for (unit, path) in found {
        if let Some(configuration) = configuration(unit)
            && let Some(profile) = profile_root(target, Path::new(configuration))
        {
            profiles.insert(profile);
        }
        if matches!(unit, UnitFile::Script { .. })
            && let Some(profile) = script_profile(target, path)
        {
            profiles.insert(profile);
        }
    }
    let mut foreign: Vec<PathBuf> = candidates
        .into_iter()
        .filter(|directory| !audited(target, directory, &profiles, &build_packages))
        .collect();
    foreign.sort_by_key(|directory| directory.components().count());
    let mut roots = Vec::new();
    for directory in foreign {
        if !roots.iter().any(|root: &PathBuf| directory.starts_with(root)) {
            roots.push(directory);
        }
    }
    roots
}

fn configuration(unit: &UnitFile) -> Option<&str> {
    match unit {
        UnitFile::Fingerprint { configuration, .. }
        | UnitFile::DepInfo { configuration, .. }
        | UnitFile::BuildOutput { configuration, .. } => Some(configuration),
        UnitFile::Script { .. } | UnitFile::Directory { .. } | UnitFile::ForeignTargetRoot => None,
    }
}

fn script_profile(target: &Path, file: &Path) -> Option<PathBuf> {
    let relative = file.strip_prefix(target).ok()?;
    let parts: Vec<Component<'_>> = relative.components().collect();
    for (index, depth) in [(1, 1), (2, 2)] {
        if !parts
            .get(index)
            .is_some_and(|part| part.as_os_str() == OsStr::new("build"))
        {
            continue;
        }
        let package = parts.get(index + 1)?.as_os_str().to_str()?;
        let old_layout = super::split(package).is_some();
        let new_layout = parts
            .get(index + 2)
            .and_then(|hash| hash.as_os_str().to_str())
            .is_some_and(crate::cache_prune::is_hash);
        if old_layout || new_layout {
            return Some(configuration_root(target, &parts, depth));
        }
    }
    None
}

fn profile_root(target: &Path, configuration: &Path) -> Option<PathBuf> {
    let mut parts = configuration.components();
    let first = parts.next()?;
    if !matches!(first, Component::Normal(_)) {
        return None;
    }
    let second = parts.next();
    if second
        .as_ref()
        .is_some_and(|part| !matches!(part, Component::Normal(_)))
        || parts.next().is_some()
    {
        return None;
    }
    let mut profile = target.join(first.as_os_str());
    if let Some(second) = second {
        profile.push(second.as_os_str());
    }
    Some(profile)
}

fn configuration_root(target: &Path, parts: &[Component<'_>], depth: usize) -> PathBuf {
    parts[..depth]
        .iter()
        .fold(target.to_path_buf(), |root, part| root.join(part.as_os_str()))
}

fn cargo_directory(component: &Component<'_>) -> bool {
    CARGO_DIRECTORIES
        .iter()
        .any(|directory| component.as_os_str() == OsStr::new(directory))
}

fn non_build_cargo_directory(component: &Component<'_>) -> bool {
    cargo_directory(component) && component.as_os_str() != OsStr::new("build")
}

fn audited(
    target: &Path,
    directory: &Path,
    profiles: &BTreeSet<PathBuf>,
    build_packages: &BTreeSet<PathBuf>,
) -> bool {
    profiles.iter().any(|profile| {
        directory == profile
            || profile
                .parent()
                .is_some_and(|parent| parent != target && directory == parent)
            || directory.strip_prefix(profile).ok().is_some_and(|relative| {
                cargo_subdirectory(directory, relative, build_packages)
            })
    })
}

fn cargo_subdirectory(
    directory: &Path,
    relative: &Path,
    build_packages: &BTreeSet<PathBuf>,
) -> bool {
    let parts: Vec<Component<'_>> = relative.components().collect();
    let Some(first) = parts.first() else {
        return false;
    };
    match first.as_os_str().to_str() {
        Some("deps" | "examples" | "incremental" | ".fingerprint") => true,
        Some("build") if parts.len() == 1 => true,
        Some("build") => build_layout(directory, &parts, build_packages),
        _ => false,
    }
}

fn build_layout(
    directory: &Path,
    parts: &[Component<'_>],
    build_packages: &BTreeSet<PathBuf>,
) -> bool {
    let Some(package) = parts.get(1) else {
        return true;
    };
    if parts.len() == 2 {
        return build_packages.contains(directory)
            || package
                .as_os_str()
                .to_str()
                .is_some_and(|name| super::split(name).is_some());
    }
    if package
        .as_os_str()
        .to_str()
        .is_some_and(|name| super::split(name).is_some())
    {
        return false;
    }
    if !parts
        .get(2)
        .and_then(|hash| hash.as_os_str().to_str())
        .is_some_and(crate::cache_prune::is_hash)
    {
        return false;
    }
    parts.len() == 3
        || parts.get(3).is_some_and(|kind| {
            matches!(kind.as_os_str().to_str(), Some("out" | "fingerprint" | "run"))
        })
}
