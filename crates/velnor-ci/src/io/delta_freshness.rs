// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::delta::{failure, safe_path};
use super::delta_source::SourceSnapshot;
use crate::cache_prune::is_hash;
use crate::error::CiError;
use velnor_model::RepoPath;

pub(super) fn invalidate(target: &Path, saved: &SourceSnapshot) -> Result<usize, CiError> {
    let directory = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let root = fs::canonicalize(directory).map_err(|e| failure(directory, &e))?;
    let text = fs::read_to_string(target.join(crate::inputs::inputs_file(
        &super::input_scopes::git_prefix(&root)?,
    )))
    .map_err(|e| failure(target, &e))?;
    if super::input_snapshot::decode(&text)?.source_identity != saved.identity {
        return Err(CiError::new(
            "delta sources differ from the saved input identity",
        ));
    }
    let before = saved.records()?;
    let tracked = super::inputs::source_files(&root)?;
    let current = SourceSnapshot {
        identity: super::delta_source::identity_of(&tracked)?,
        tracked,
    };
    let after = current.records()?;
    if before == after {
        write_invalidation_receipt(target, &BTreeSet::new())?;
        return Ok(0);
    }
    let differing = before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .map(RepoPath::as_str);
    let kept = kept_packages(&root, affected_packages(&root, target, differing).as_ref());
    let fingerprints = fingerprints(target, &kept)?;
    let removed = fingerprints.len();
    let units: BTreeSet<String> = fingerprints
        .iter()
        .filter_map(|path| path.parent()?.strip_prefix(target).ok())
        .filter(|path| cargo_unit_path(path))
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    record_then_remove(target, &units, &fingerprints)?;
    Ok(removed)
}

fn record_then_remove(
    target: &Path,
    units: &BTreeSet<String>,
    paths: &[PathBuf],
) -> Result<(), CiError> {
    write_invalidation_receipt(target, units)?;
    for path in paths {
        safe_path(path)?;
        super::delta_tree::remove_node(path)?;
    }
    Ok(())
}

pub(super) fn remove_invalidation_receipt(target: &Path) -> Result<(), CiError> {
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
    for directory in directories {
        if directory.is_dir() && !directory.join("fingerprint").exists() {
            super::delta_tree::remove_node(&directory)?;
        }
    }
    match fs::remove_file(target.join(".velnor-invalidated-units")) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(failure(target, &error)),
    }
}

pub(super) fn invalidated_unit(unit: &Path) -> bool {
    let Some(target) = unit.ancestors().nth(4) else {
        return false;
    };
    let Ok(relative) = unit.strip_prefix(target) else {
        return false;
    };
    cargo_unit_path(relative)
        && fs::read_to_string(target.join(".velnor-invalidated-units")).is_ok_and(|receipt| {
            receipt
                .lines()
                .any(|line| line == relative.to_string_lossy())
        })
}

fn cargo_unit_path(path: &Path) -> bool {
    let parts: Vec<_> = path.components().collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
        && parts[1].as_os_str() == "build"
        && is_hash(parts[3].as_os_str().to_str().unwrap_or_default())
}

fn write_invalidation_receipt(target: &Path, units: &BTreeSet<String>) -> Result<(), CiError> {
    let path = target.join(".velnor-invalidated-units");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let temporary = target.join(format!(
        ".velnor-invalidated-units-{}-{nonce}",
        std::process::id()
    ));
    let contents = units.iter().fold(String::new(), |mut contents, unit| {
        contents.push_str(unit);
        contents.push('\n');
        contents
    });
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|e| failure(&temporary, &e))?;
    let result = file
        .write_all(contents.as_bytes())
        .map(|()| drop(file))
        .and_then(|()| fs::rename(&temporary, &path));
    if let Err(error) = result {
        drop(fs::remove_file(&temporary));
        return Err(failure(&temporary, &error));
    }
    Ok(())
}

type PackageId = (String, String, Option<String>);

fn kept_packages(root: &Path, impact: Option<&Impact>) -> BTreeSet<String> {
    let Ok(text) = fs::read_to_string(root.join("Cargo.lock")) else {
        return BTreeSet::new();
    };
    let Ok(lock) = text.parse::<toml::Table>() else {
        return BTreeSet::new();
    };
    let mut names: BTreeMap<String, bool> = BTreeMap::new();
    for package in lock
        .get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(name) = package.get("name").and_then(toml::Value::as_str) else {
            return BTreeSet::new();
        };
        let text = |key| package.get(key).and_then(toml::Value::as_str);
        let source = text("source");
        let id: PackageId = (
            name.to_owned(),
            text("version").unwrap_or_default().to_owned(),
            source.map(ToOwned::to_owned),
        );
        let keep = match (impact, source) {
            (_, Some(source))
                if ["registry+", "sparse+", "git+"]
                    .iter()
                    .any(|kind| source.starts_with(kind)) =>
            {
                true
            }
            (Some(Impact::Nothing), _) => true,
            (Some(Impact::Unaffected(members)), _) => members.contains(&id),
            (None, _) => false,
        };
        *names.entry(id.0).or_insert(true) &= keep;
    }
    names
        .into_iter()
        .filter_map(|(name, keep)| keep.then_some(name))
        .collect()
}

enum Impact {
    Nothing,
    Unaffected(BTreeSet<PackageId>),
}

fn affected_packages<'a>(
    root: &Path,
    target: &Path,
    differing: impl IntoIterator<Item = &'a str>,
) -> Option<Impact> {
    let checkout = super::report_checkout::read(root).ok()?;
    let facts = velnor_rust::detect(&checkout.checkout.view).ok()?;
    let target = fs::canonicalize(target).ok()?;
    let owner = facts.rust_roots.iter().find(|candidate| {
        fs::canonicalize(checkout.checkout.root.join(candidate.target_dir.as_str()))
            .is_ok_and(|directory| directory == target)
    })?;
    let affected = super::inputs::changed_packages::changed_packages(&facts, owner, differing)?;
    if affected.is_empty() {
        return Some(Impact::Nothing);
    }
    Some(Impact::Unaffected(
        owner
            .members
            .iter()
            .filter(|member| !affected.contains(member.name.as_str()))
            .map(|member| {
                (
                    member.name.to_string(),
                    member.version.clone().unwrap_or_default(),
                    None,
                )
            })
            .collect(),
    ))
}

/// The package that owns a fingerprint directory of Cargo 1.100, `build/<package>/<hash>/fingerprint`.
fn unit_package(path: &Path) -> Option<&str> {
    let mut parents = path.parent()?.ancestors();
    let hash = parents.next()?.file_name()?.to_str()?;
    let package = parents.next()?.file_name()?.to_str()?;
    let build = parents.next()?.file_name()?;
    (path.file_name()? == "fingerprint" && build == "build" && is_hash(hash)).then_some(package)
}

/// The package that owns a `.fingerprint` directory named `<package>-<16 hex digits>`.
fn fingerprint_package(name: &std::ffi::OsStr) -> Option<&str> {
    let (package, hash) = name.to_str()?.rsplit_once('-')?;
    (hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(package)
}

fn fingerprints(target: &Path, external: &BTreeSet<String>) -> Result<Vec<PathBuf>, CiError> {
    let mut result = Vec::new();
    for path in super::delta_tree::paths(target)? {
        if let Some(package) = unit_package(&path) {
            if !external.contains(package) {
                let full = target.join(&path);
                if fs::symlink_metadata(&full)
                    .map_err(|e| failure(&full, &e))?
                    .is_dir()
                {
                    result.push(full);
                }
            }
        } else if path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name == ".fingerprint")
        {
            if path
                .file_name()
                .and_then(fingerprint_package)
                .is_some_and(|package| external.contains(package))
            {
                continue;
            }
            let full = target.join(&path);
            if fs::symlink_metadata(&full)
                .map_err(|e| failure(&full, &e))?
                .is_dir()
            {
                result.push(full);
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
#[path = "delta_freshness/tests.rs"]
mod tests;
