// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Component, Path, PathBuf};

use super::evidence::{Project, canonical, projects};
use crate::error::CiError;
use crate::io::units::build_package;

fn owning_project(projects: Vec<Project>, package: &str) -> Option<Project> {
    let mut owners = projects
        .into_iter()
        .filter(|project| project.package.as_deref() == Some(package));
    let owner = owners.next()?;
    owners.next().is_none().then_some(owner)
}

pub(in crate::io::audit) fn lies_inside_project(
    root: &Path,
    file: &Path,
    path: &str,
) -> Result<bool, CiError> {
    let (Some(root), Some(package)) = (canonical(root), build_package(file)) else {
        return Ok(false);
    };
    let Some(owner) = owning_project(projects(&root)?, &package) else {
        return Ok(false);
    };
    Ok(canonical(&owner.directory).is_some_and(|project: PathBuf| {
        project.starts_with(&root)
            && canonical(&project.join(path)).is_some_and(|resolved| resolved.starts_with(&project))
    }))
}

pub(in crate::io::audit) fn climbs(path: &str) -> bool {
    Path::new(path)
        .components()
        .any(|part| part == Component::ParentDir)
}

fn locked_sources(lock: &toml::Table, name: &str) -> Option<Vec<Option<String>>> {
    let sources: Vec<Option<String>> = lock
        .get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
        .filter(|package| package.get("name").and_then(toml::Value::as_str) == Some(name))
        .map(|package| {
            package
                .get("source")
                .and_then(toml::Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    (!sources.is_empty()).then_some(sources)
}

fn external_source(source: &str) -> bool {
    ["registry+", "sparse+", "git+https://", "git+ssh://"]
        .iter()
        .any(|prefix| source.starts_with(prefix))
}

pub(in crate::io::audit) fn is_external_package(root: &Path, name: &str) -> Result<bool, CiError> {
    let holders: Vec<Vec<Option<String>>> = projects(root)?
        .iter()
        .filter_map(|project| project.lock.as_ref())
        .filter_map(|lock| locked_sources(lock, name))
        .collect();
    Ok(match holders.as_slice() {
        [sources] => sources
            .iter()
            .all(|source| source.as_deref().is_some_and(external_source)),
        _ => false,
    })
}
