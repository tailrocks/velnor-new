// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn isolate_mise<'a>(command: &'a mut Command, scratch: &Path) -> &'a mut Command {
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
    let inside = one_spelling(data);
    let tools = entries(&data.join("installs"));
    let versions: Vec<PathBuf> = tools.iter().flat_map(|tool| entries(tool)).collect();
    tools
        .into_iter()
        .filter(|tool| tool.is_symlink())
        .chain(versions)
        .filter_map(|link| {
            let target = std::fs::read_link(&link).ok()?;
            let plain = one_spelling(&target);
            (!plain.starts_with(&inside) && roots.iter().any(|root| plain.starts_with(root)))
                .then_some((link, target))
        })
        .collect()
}

fn one_spelling(path: &Path) -> PathBuf {
    match path.strip_prefix("/private") {
        Ok(rest) if rest.starts_with("tmp") || rest.starts_with("var") => Path::new("/").join(rest),
        _ => path.to_path_buf(),
    }
}

fn entries(directory: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(directory)
        .map_or_default(|found| found.flatten().map(|entry| entry.path()).collect())
}

#[must_use]
pub fn machine_temporary_mise_links() -> Vec<(PathBuf, PathBuf)> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let data = set("MISE_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| set("XDG_DATA_HOME").map(|root| PathBuf::from(root).join("mise")))
        .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".local/share/mise")));
    data.map_or_default(|data| temporary_mise_links(&data))
}

/// Checks that no mise install symlink of the machine points into a temporary
/// directory, the state a command with a scratch `CARGO_HOME` leaves behind.
///
/// # Panics
///
/// Panics when such a symlink exists.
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
