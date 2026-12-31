// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Component, Path, PathBuf};
use std::process::Command;

pub fn isolate_mise<'a>(command: &'a mut Command, scratch: &Path) -> &'a mut Command {
    for (name, _) in std::env::vars_os() {
        let text = name.to_string_lossy();
        if text.starts_with("__MISE_") || text == "MISE_SHELL" {
            command.env_remove(&name);
        }
    }
    let mise = scratch.join("mise");
    for (name, file) in [
        ("MISE_DATA_DIR", "data"),
        ("MISE_CACHE_DIR", "cache"),
        ("MISE_STATE_DIR", "state"),
        ("MISE_GLOBAL_CONFIG_FILE", "global.toml"),
    ] {
        command.env(name, mise.join(file));
    }
    command
        .env("MISE_TRUSTED_CONFIG_PATHS", scratch)
        .env("MISE_DISABLE_TOOLS", "rust")
        .env("MISE_OFFLINE", "1")
}

#[must_use]
pub fn temporary_mise_links(data: &Path) -> Vec<(PathBuf, PathBuf)> {
    links_into_temporary(data, &std::env::temp_dir())
}

fn links_into_temporary(data: &Path, run: &Path) -> Vec<(PathBuf, PathBuf)> {
    let resolved = std::fs::canonicalize(run).ok();
    let roots: Vec<PathBuf> = ["/tmp", "/var/folders"]
        .into_iter()
        .map(PathBuf::from)
        .chain(resolved)
        .chain([run.to_path_buf()])
        .map(|root| one_spelling(&root))
        .collect();
    let inside = one_spelling(&std::fs::canonicalize(data).unwrap_or_else(|_| normalize(data)));
    let tools = entries(&data.join("installs"));
    let versions: Vec<PathBuf> = tools.iter().flat_map(|tool| entries(tool)).collect();
    tools
        .into_iter()
        .filter(|tool| tool.is_symlink())
        .chain(versions)
        .filter_map(|link| {
            let target = std::fs::read_link(&link).ok()?;
            let plain = one_spelling(&resolved_target(&link, &target));
            (!plain.starts_with(&inside) && roots.iter().any(|root| plain.starts_with(root)))
                .then_some((link, target))
        })
        .collect()
}

fn resolved_target(link: &Path, target: &Path) -> PathBuf {
    let joined = if target.is_absolute() {
        target.to_path_buf()
    } else {
        link.parent()
            .map_or_else(|| target.to_path_buf(), |parent| parent.join(target))
    };
    std::fs::canonicalize(&joined).unwrap_or_else(|_| normalize(&joined))
}

fn normalize(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match normalized.components().next_back() {
                Some(Component::RootDir) => {}
                None => normalized.push(".."),
                _ => {
                    normalized.pop();
                }
            },
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn one_spelling(path: &Path) -> PathBuf {
    match path.strip_prefix("/private") {
        Ok(rest) if rest.starts_with("tmp") || rest.starts_with("var") => Path::new("/").join(rest),
        _ => path.to_path_buf(),
    }
}

fn entries(directory: &Path) -> Vec<PathBuf> {
    match std::fs::read_dir(directory) {
        Ok(found) => found
            .map(|entry| {
                entry
                    .unwrap_or_else(|error| {
                        unreachable!("cannot read {}: {error}", directory.display())
                    })
                    .path()
            })
            .collect(),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Vec::new()
        }
        Err(error) => unreachable!("cannot read {}: {error}", directory.display()),
    }
}

#[must_use]
pub fn machine_temporary_mise_links() -> Vec<(PathBuf, PathBuf)> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let home = set("HOME").map(|home| PathBuf::from(home).join(".local/share/mise"));
    let configured = set("MISE_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| set("XDG_DATA_HOME").map(|root| PathBuf::from(root).join("mise")))
        .or_else(|| home.clone());
    let mut directories: Vec<PathBuf> = configured.into_iter().chain(home).collect();
    directories.sort();
    directories.dedup();
    directories
        .into_iter()
        .flat_map(|data| temporary_mise_links(&data))
        .collect()
}

#[expect(
    clippy::missing_panics_doc,
    reason = "assertion helper: callers rely on the panic"
)]
pub fn assert_no_temporary_mise_links() {
    assert_eq!(
        machine_temporary_mise_links(),
        Vec::new(),
        "mise installs point into a temporary directory"
    );
}

#[cfg(test)]
#[path = "mise_homes_tests.rs"]
mod tests;
