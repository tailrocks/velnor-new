// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! Relative paths in files that a Cargo nested below a declared target root wrote. Their base is
//! not recorded, so the audit credits one only when it can prove the path names nothing tracked.

use std::path::{Path, PathBuf};

/// The directories of a nested target root that a relative dep-info path can be relative to: the
/// root itself and its immediate children that hold a `Cargo.toml` (trybuild writes its generated
/// project to `<root>/<name>/`).
pub(in crate::io::audit) fn project_directories(root: &Path) -> Vec<PathBuf> {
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

/// Whether `path`, relative to some project directory of `root`, is a file inside the root. Every
/// project directory where it exists, once symbolic links are followed, must be inside the root.
pub(in crate::io::audit) fn lies_inside_root(root: &Path, path: &str) -> bool {
    let Ok(root) = std::fs::canonicalize(root) else {
        return false;
    };
    let mut inside = false;
    for project in project_directories(&root) {
        match std::fs::canonicalize(project.join(path)) {
            Ok(resolved) if resolved.starts_with(&root) => inside = true,
            Ok(_) => return false,
            Err(_) => {}
        }
    }
    inside
}

/// The package a build-script output file belongs to: `build/<package>/<hash>/run/stdout` or
/// `build/<package>-<hash>/output`.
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

/// Whether every package called `name` in a nested project's `Cargo.lock` comes from a registry or
/// git, so its build script runs in a directory outside the repository. A package with no
/// `source`, a missing lockfile or a missing package all answer no.
pub(in crate::io::audit) fn is_external_package(root: &Path, name: &str) -> bool {
    let mut found = false;
    for project in project_directories(root) {
        let Ok(text) = std::fs::read_to_string(project.join("Cargo.lock")) else {
            continue;
        };
        let Ok(lock) = text.parse::<toml::Table>() else {
            return false;
        };
        let packages = lock
            .get("package")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_table)
            .filter(|package| package.get("name").and_then(toml::Value::as_str) == Some(name));
        for package in packages {
            if package.get("source").is_none() {
                return false;
            }
            found = true;
        }
    }
    found
}
