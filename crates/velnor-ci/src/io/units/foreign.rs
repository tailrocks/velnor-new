// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use velnor_model::RepoPath;
use velnor_rust::{NestedTargetDirFault, Reason};

use super::{Scanned, UnitFile};
use crate::error::CiError;

pub(super) fn finish_scan(
    target: &Path,
    mut found: Vec<(UnitFile, PathBuf)>,
    mut artifacts: Vec<PathBuf>,
    dep_infos: Vec<PathBuf>,
    irregular: &[PathBuf],
    output_directories: &BTreeSet<PathBuf>,
    nested_target_dirs: &[RepoPath],
) -> Result<Scanned, CiError> {
    let foreign = roots(target, nested_target_dirs, &found)?;
    let owner = |path: &Path| foreign.iter().find(|root| path.starts_with(root)).cloned();
    let foreign_dep_infos: Vec<(UnitFile, PathBuf)> = dep_infos
        .into_iter()
        .filter_map(|path| {
            Some((
                UnitFile::ForeignTargetDepInfo {
                    root: owner(&path)?,
                },
                path,
            ))
        })
        .collect();
    let under = |path: &Path| owner(path).is_some();
    let foreign_outputs: Vec<(UnitFile, PathBuf)> = found
        .iter()
        .filter(|(unit, _)| matches!(unit, UnitFile::BuildOutput { .. }))
        .map(|(_, path)| path)
        .chain(irregular)
        .filter_map(|path| {
            Some((
                UnitFile::ForeignBuildOutput { root: owner(path)? },
                path.clone(),
            ))
        })
        .collect();
    require_build_outputs(&foreign_dep_infos, &foreign_outputs)?;
    found.retain(|(_, path)| !under(path));
    artifacts.retain(|path| !under(path));
    let built = output_directories.iter().any(|directory| !under(directory));
    found.extend(
        foreign
            .into_iter()
            .map(|path| (UnitFile::ForeignTargetRoot, path))
            .chain(foreign_dep_infos)
            .chain(foreign_outputs),
    );
    Ok(Scanned {
        found,
        built,
        artifacts,
    })
}

pub(in crate::io) fn build_package(file: &Path) -> Option<String> {
    let names: Vec<&str> = file.iter().filter_map(|part| part.to_str()).collect();
    let build = names.iter().rposition(|name| *name == "build")?;
    let unit = *names.get(build + 1)?;
    let hashed = |name: &str| name.len() == 16 && name.bytes().all(|byte| byte.is_ascii_hexdigit());
    if names.get(build + 2).is_some_and(|next| hashed(next)) {
        return Some(unit.to_owned());
    }
    let (package, hash) = unit.rsplit_once('-')?;
    hashed(hash).then(|| package.to_owned())
}

fn require_build_outputs(
    dep_infos: &[(UnitFile, PathBuf)],
    outputs: &[(UnitFile, PathBuf)],
) -> Result<(), CiError> {
    let scripts = dep_infos.iter().map(|(_, path)| path).filter(|path| {
        path.file_name()
            .and_then(OsStr::to_str)
            .is_some_and(|name| name.starts_with("build_script_"))
    });
    for script in scripts {
        let package = build_package(script);
        let present = package.is_some()
            && outputs
                .iter()
                .any(|(_, output)| build_package(output) == package);
        if !present {
            return Err(CiError::new(format!(
                "{} is a nested build script with no output file (run/stdout or output) beside it; the audit needs it as a regular file to read its rerun-if-changed lines",
                script.display()
            )));
        }
    }
    Ok(())
}

pub(super) fn roots(
    target: &Path,
    declared: &[RepoPath],
    found: &[(UnitFile, PathBuf)],
) -> Result<Vec<PathBuf>, CiError> {
    let profiles = profile_directories(target, found);
    let mut roots = BTreeSet::new();
    for entry in declared {
        let path = target.join(entry.as_str());
        let exists = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_dir() => true,
            Ok(_) => return Err(invalid_directory(entry)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => {
                return Err(CiError::new(format!(
                    "cannot inspect declared nested target directory {}: {error}",
                    path.display()
                )));
            }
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
        if exists {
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
        UnitFile::Directory { .. }
        | UnitFile::ForeignTargetRoot
        | UnitFile::ForeignBuildOutput { .. }
        | UnitFile::ForeignTargetDepInfo { .. } => None,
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
