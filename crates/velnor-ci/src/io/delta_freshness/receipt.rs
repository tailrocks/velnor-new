// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::super::delta::{failure, safe_path};
use super::super::delta_freshness::cargo_unit_path;
use super::super::units::{self, UnitFile, artifact, owns_dep_info};
use crate::error::CiError;

pub(in crate::io) fn remove_invalidation_receipt(target: &Path) -> Result<(), CiError> {
    let receipt = target.join(".velnor-invalidated-units");
    let contents = match fs::read_to_string(&receipt) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(failure(target, &error)),
    };
    let units: Vec<&Path> = contents.lines().map(Path::new).collect();
    if !units.iter().all(|unit| cargo_unit_path(unit)) {
        return Err(CiError::new("invalid unit in invalidation receipt"));
    }
    let directories: Vec<PathBuf> = units.iter().map(|unit| target.join(unit)).collect();
    for directory in &directories {
        safe_path(directory)?;
        match fs::symlink_metadata(directory) {
            Ok(metadata) if !metadata.is_dir() => {
                return Err(CiError::new("invalid unit in invalidation receipt"));
            }
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(failure(directory, &error));
            }
            _ => {}
        }
    }
    let removed: Vec<_> = directories
        .iter()
        .filter(|directory| directory.is_dir() && !directory.join("fingerprint").exists())
        .cloned()
        .collect();
    let exports = exports_to_remove(target, units.iter().copied(), &removed)?;
    for path in exports.iter().chain(&removed) {
        safe_path(path)?;
    }
    for path in &exports {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => {
                return Err(CiError::new(
                    "invalid exported artifact in invalidation receipt",
                ));
            }
            Err(error) => return Err(failure(path, &error)),
        }
    }
    for path in exports {
        super::super::delta_tree::remove_node(&path)?;
    }
    for directory in removed {
        super::super::delta_tree::remove_node(&directory)?;
    }
    match fs::remove_file(receipt) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(failure(target, &error)),
    }
}

fn exports_to_remove<'a>(
    target: &Path,
    units: impl IntoIterator<Item = &'a Path>,
    removed: &[PathBuf],
) -> Result<BTreeSet<PathBuf>, CiError> {
    let mut result = BTreeSet::new();
    if removed.is_empty() {
        return Ok(result);
    }
    let tree = super::super::delta_tree::paths(target)?;
    for unit in units {
        let directory = target.join(unit);
        if !removed.contains(&directory) {
            continue;
        }
        let configuration = configuration(unit).ok_or_else(invalid_receipt)?;
        let configuration_path = target.join(&configuration);
        let configuration_name = configuration.to_string_lossy();
        let stems = unit_dep_info_stems(&directory)?;
        if stems.is_empty() {
            continue;
        }
        let remaining = remaining_dep_info_stems(target, &tree, &configuration_name, removed);
        for export_root in [configuration_path.clone(), configuration_path.join("deps")] {
            let entries = match fs::read_dir(&export_root) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(failure(&export_root, &error)),
            };
            for entry in entries {
                let entry = entry.map_err(|error| failure(&export_root, &error))?;
                let path = entry.path();
                if !artifact(&entry.file_name())
                    || !stems
                        .iter()
                        .any(|stem| owns_dep_info(stem, &path, &configuration_path))
                    || remaining
                        .iter()
                        .any(|stem| owns_dep_info(stem, &path, &configuration_path))
                {
                    continue;
                }
                result.insert(path);
            }
        }
    }
    Ok(result)
}

fn unit_dep_info_stems(directory: &Path) -> Result<Vec<String>, CiError> {
    let out = directory.join("out");
    let entries = match fs::read_dir(&out) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(failure(&out, &error)),
    };
    let mut stems = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| failure(&out, &error))?;
        let path = entry.path();
        let Some(stem) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".d"))
            .filter(|stem| !stem.starts_with("build_script_"))
        else {
            continue;
        };
        safe_path(&path)?;
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => stems.push(stem.to_owned()),
            Ok(_) => return Err(CiError::new("invalid dep-info in invalidation receipt")),
            Err(error) => return Err(failure(&path, &error)),
        }
    }
    Ok(stems)
}

fn remaining_dep_info_stems(
    target: &Path,
    tree: &BTreeSet<PathBuf>,
    configuration: &str,
    removed: &[PathBuf],
) -> Vec<String> {
    tree.iter()
        .filter(|path| {
            !removed.iter().any(|directory| {
                path.starts_with(directory.strip_prefix(target).unwrap_or(directory))
            })
        })
        .filter_map(|path| match units::unit_file(path) {
            Some(UnitFile::DepInfo {
                configuration: found,
                stem,
                ..
            }) if found == configuration => Some(stem),
            _ => None,
        })
        .collect()
}

fn configuration(unit: &Path) -> Option<PathBuf> {
    let parts: Vec<_> = unit.components().collect();
    let build = parts.iter().position(|part| part.as_os_str() == "build")?;
    (build == 1 || build == 2).then(|| {
        parts[..build]
            .iter()
            .fold(PathBuf::new(), |mut path, part| {
                path.push(part.as_os_str());
                path
            })
    })
}

fn invalid_receipt() -> CiError {
    CiError::new("invalid unit in invalidation receipt")
}

pub(in crate::io) fn invalidated_unit(unit: &Path) -> bool {
    let candidates: Vec<_> = [4, 5]
        .into_iter()
        .filter_map(|depth| {
            let target = unit.ancestors().nth(depth)?;
            let relative = unit.strip_prefix(target).ok()?;
            cargo_unit_path(relative).then_some((target, relative))
        })
        .collect();
    let candidate = candidates
        .iter()
        .find(|(target, _)| cargo_target_root(target))
        .copied()
        .or_else(|| {
            candidates
                .iter()
                .find(|(_, relative)| relative.components().count() == 5)
                .copied()
        })
        .or_else(|| candidates.first().copied());
    let Some((target, relative)) = candidate else {
        return false;
    };
    let Ok(receipt) = fs::read_to_string(target.join(".velnor-invalidated-units")) else {
        return false;
    };
    receipt.lines().all(|line| cargo_unit_path(Path::new(line)))
        && receipt
            .lines()
            .any(|line| line == relative.to_string_lossy())
}

fn cargo_target_root(target: &Path) -> bool {
    fs::symlink_metadata(target.join(".rustc_info.json")).is_ok_and(|metadata| metadata.is_file())
}
