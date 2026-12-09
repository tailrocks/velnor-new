// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

const SWITCHES: [&str; 2] = ["UPDATE_GOLDENS", "UPDATE_TRUST_SNAPSHOTS"];
const SKIPPED_DIRS: [&str; 3] = ["target", ".git", "node_modules"];

/// Whether an update switch asks to rewrite committed files. A request under CI is an error, so a
/// switch forced into the environment by a committed config cannot rewrite what the run checks.
pub(crate) fn update_allowed(value: Option<&OsStr>, ci: bool) -> Result<bool, String> {
    let requested = crate::golden::update_requested(value);
    if requested && ci {
        return Err("the update switches are refused when CI or GITHUB_ACTIONS is set".to_owned());
    }
    Ok(requested)
}

/// Reads the named update switch and the CI markers from the environment; an error when refused.
pub(crate) fn update_switch(name: &str) -> Result<bool, String> {
    let ci = ["CI", "GITHUB_ACTIONS"].iter().any(|key| std::env::var_os(key).is_some());
    update_allowed(std::env::var_os(name).as_deref(), ci).map_err(|reason| format!("{name}: {reason}"))
}

fn is_cargo_or_nextest_config(path: &Path) -> bool {
    let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
    let parent = path.parent().and_then(Path::file_name).and_then(OsStr::to_str).unwrap_or_default();
    (parent == ".cargo" && matches!(name, "config" | "config.toml")) || (parent == ".config" && name == "nextest.toml")
}

fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
    for item in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = item.path();
        if path.is_dir() {
            if !SKIPPED_DIRS.iter().any(|skipped| path.file_name().is_some_and(|name| name == *skipped)) {
                walk(&path, found);
            }
        } else if is_cargo_or_nextest_config(&path)
            && fs::read_to_string(&path).is_ok_and(|text| SWITCHES.iter().any(|switch| text.contains(switch)))
        {
            found.push(path);
        }
    }
}

pub(crate) fn config_files_setting_update_switches(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(root, &mut found);
    found.sort();
    found
}
