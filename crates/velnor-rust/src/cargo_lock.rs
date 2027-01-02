// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use velnor_model::{PackageName, RepoPath, RustMetadata};

use crate::lock::LockError;

const SUPPORTED_FORMATS: &[i64] = &[3, 4];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: Option<toml::Value>,
    #[serde(default)]
    package: Vec<Entry>,
    patch: Option<toml::Value>,
    metadata: Option<toml::Value>,
    root: Option<toml::Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    version: String,
    source: Option<String>,
    checksum: Option<String>,
    #[serde(default)]
    dependencies: Vec<String>,
}

#[derive(Debug)]
pub(crate) struct CargoLock {
    pub(crate) format: i64,
    pub(crate) patch: Option<toml::Value>,
    pub(crate) packages: Vec<Package>,
}

#[derive(Debug)]
pub(crate) struct Package {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) source: Option<String>,
    pub(crate) checksum: Option<String>,
    pub(crate) dependencies: Vec<usize>,
}

impl CargoLock {
    pub(crate) fn parse(text: &str) -> Result<Self, LockError> {
        let document: Document =
            toml::from_str(text).map_err(|error| LockError::new(error.message().to_owned()))?;
        let format = match document.version {
            Some(toml::Value::Integer(format)) if SUPPORTED_FORMATS.contains(&format) => format,
            other => {
                return Err(LockError::new(format!(
                    "lockfile format {other:?} is not one of {SUPPORTED_FORMATS:?}"
                )));
            }
        };
        if document.metadata.is_some() || document.root.is_some() {
            return Err(LockError::new("lockfile has a [metadata] or [root] table"));
        }
        let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (index, entry) in document.package.iter().enumerate() {
            by_name.entry(&entry.name).or_default().push(index);
        }
        let packages = document
            .package
            .iter()
            .map(|entry| {
                Ok(Package {
                    name: entry.name.clone(),
                    version: entry.version.clone(),
                    source: entry.source.clone(),
                    checksum: entry.checksum.clone(),
                    dependencies: entry
                        .dependencies
                        .iter()
                        .map(|reference| resolve(&document.package, &by_name, reference))
                        .collect::<Result<_, _>>()?,
                })
            })
            .collect::<Result<_, LockError>>()?;
        Ok(Self {
            format,
            patch: document.patch,
            packages,
        })
    }
}

pub(crate) fn possible_patch_consumers(
    metadata: &RustMetadata,
    patch_targets: &BTreeMap<RepoPath, PackageName>,
    lock: &CargoLock,
) -> Option<Vec<RepoPath>> {
    let identities: Option<BTreeSet<(&str, &str)>> = patch_targets
        .iter()
        .map(|(manifest, name)| {
            let mut packages = metadata
                .members
                .iter()
                .filter(|package| &package.manifest == manifest);
            let package = packages.next()?;
            if packages.next().is_some() || package.name.as_str() != name.as_str() {
                return None;
            }
            Some((name.as_str(), package.version.as_deref()?))
        })
        .collect();
    let identities = identities?;
    if identities.len() != patch_targets.len() {
        return None;
    }
    let mut reached = patch_entries(lock, &identities)?;
    close_patch_dependencies(lock, &mut reached);
    patch_consumers(metadata, lock, &reached)
}

fn patch_entries(lock: &CargoLock, identities: &BTreeSet<(&str, &str)>) -> Option<BTreeSet<usize>> {
    let mut reached = BTreeSet::new();
    for (name, version) in identities {
        let mut found = lock.packages.iter().enumerate().filter(|(_, package)| {
            package.source.is_none()
                && package.name.as_str() == *name
                && package.version.as_str() == *version
        });
        let (index, _) = found.next()?;
        if found.next().is_some() {
            return None;
        }
        reached.insert(index);
    }
    Some(reached)
}

fn close_patch_dependencies(lock: &CargoLock, reached: &mut BTreeSet<usize>) {
    loop {
        let previous = reached.len();
        for (index, package) in lock.packages.iter().enumerate() {
            if package
                .dependencies
                .iter()
                .any(|dependency| reached.contains(dependency))
            {
                reached.insert(index);
            }
        }
        if reached.len() == previous {
            return;
        }
    }
}

fn patch_consumers(
    metadata: &RustMetadata,
    lock: &CargoLock,
    reached: &BTreeSet<usize>,
) -> Option<Vec<RepoPath>> {
    let mut consumers = Vec::new();
    for member in &metadata.members {
        let matches: Vec<usize> = lock
            .packages
            .iter()
            .enumerate()
            .filter(|(_, package)| {
                package.source.is_none()
                    && package.name == member.name.as_str()
                    && member.version.as_deref() == Some(package.version.as_str())
            })
            .map(|(index, _)| index)
            .collect();
        if matches.len() != 1 {
            return None;
        }
        let package = &lock.packages[*matches.first()?];
        if member.dependencies.iter().any(|dependency| {
            !package.dependencies.iter().any(|index| {
                lock.packages.get(*index).is_some_and(|dependency_package| {
                    dependency_package.name == dependency.name.as_str()
                })
            })
        }) {
            return None;
        }
        let identity_members = metadata.members.iter().filter(|candidate| {
            candidate.name == member.name && candidate.version == member.version
        });
        if identity_members.count() > 1
            && matches.first().is_some_and(|index| reached.contains(index))
        {
            return None;
        }
        if reached.contains(&matches[0]) {
            consumers.push(member.manifest.clone());
        }
    }
    Some(consumers)
}

fn resolve(
    entries: &[Entry],
    by_name: &BTreeMap<&str, Vec<usize>>,
    reference: &str,
) -> Result<usize, LockError> {
    let mut parts = reference.splitn(3, ' ');
    let name = parts.next().unwrap_or_default();
    let version = parts.next();
    let source = parts
        .next()
        .map(|source| source.trim_start_matches('(').trim_end_matches(')'));
    let mut found = by_name
        .get(name)
        .into_iter()
        .flatten()
        .copied()
        .filter(|index| {
            let entry = &entries[*index];
            version.is_none_or(|version| entry.version == version)
                && source.is_none_or(|source| source_matches(entry.source.as_deref(), source))
        });
    match (found.next(), found.next()) {
        (Some(index), None) => Ok(index),
        _ => Err(LockError::new(format!(
            "dependency {reference:?} does not name exactly one package"
        ))),
    }
}

fn source_matches(entry: Option<&str>, reference: &str) -> bool {
    let Some(entry) = entry else {
        return false;
    };
    if entry == reference {
        return true;
    }
    if reference.contains('#') {
        return false;
    }
    let (Some(entry), Some(reference)) =
        (entry.strip_prefix("git+"), reference.strip_prefix("git+"))
    else {
        return false;
    };
    let Some((base, commit)) = entry.rsplit_once('#') else {
        return false;
    };
    base == reference && !commit.is_empty() && commit.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
#[path = "cargo_lock_tests.rs"]
mod tests;
