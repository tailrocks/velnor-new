// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Component, Path, PathBuf};

fn project_directories(root: &Path) -> Vec<PathBuf> {
    let children = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path());
    std::iter::once(root.to_path_buf())
        .chain(children)
        .filter(|directory| directory.join("Cargo.toml").is_file())
        .collect()
}

fn package_name(project: &Path) -> Option<String> {
    let manifest: toml::Table = std::fs::read_to_string(project.join("Cargo.toml"))
        .ok()?
        .parse()
        .ok()?;
    manifest
        .get("package")?
        .get("name")?
        .as_str()
        .map(str::to_owned)
}

fn owning_project(root: &Path, package: &str) -> Option<PathBuf> {
    let mut owners = project_directories(root)
        .into_iter()
        .filter(|project| package_name(project).as_deref() == Some(package));
    let owner = owners.next()?;
    owners.next().is_none().then_some(owner)
}

pub(in crate::io::audit) fn lies_inside_project(root: &Path, file: &Path, path: &str) -> bool {
    let (Ok(root), Some(package)) = (std::fs::canonicalize(root), build_package(file)) else {
        return false;
    };
    owning_project(&root, &package)
        .and_then(|project| std::fs::canonicalize(project).ok())
        .is_some_and(|project| {
            project.starts_with(&root)
                && std::fs::canonicalize(project.join(path))
                    .is_ok_and(|resolved| resolved.starts_with(&project))
        })
}

pub(in crate::io::audit) fn build_package(file: &Path) -> Option<String> {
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

pub(in crate::io::audit) fn climbs(path: &str) -> bool {
    Path::new(path)
        .components()
        .any(|part| part == Component::ParentDir)
}

fn locked_sources(project: &Path, name: &str) -> Option<Vec<Option<String>>> {
    let text = std::fs::read_to_string(project.join("Cargo.lock")).ok()?;
    let Ok(lock) = text.parse::<toml::Table>() else {
        return Some(vec![None]);
    };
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

pub(in crate::io::audit) fn is_external_package(root: &Path, name: &str) -> bool {
    let holders: Vec<Vec<Option<String>>> = project_directories(root)
        .iter()
        .filter_map(|project| locked_sources(project, name))
        .collect();
    match holders.as_slice() {
        [sources] => sources
            .iter()
            .all(|source| source.as_deref().is_some_and(external_source)),
        _ => false,
    }
}
