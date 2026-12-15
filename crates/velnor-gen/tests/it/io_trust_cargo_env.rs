// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use crate::io_trust_snapshot::UPDATE_SWITCH;

pub(crate) const SWITCHES: [&str; 2] = ["UPDATE_GOLDENS", UPDATE_SWITCH];
const SKIPPED: [&str; 3] = [".git", "target", "node_modules"];

pub(crate) fn names_a_switch(text: &str) -> bool {
    let lowered = text.to_ascii_lowercase();
    SWITCHES.iter().any(|switch| lowered.contains(&switch.to_ascii_lowercase()))
}

fn is_environment_config(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let parent = path.parent().and_then(Path::file_name).and_then(|name| name.to_str()).unwrap_or_default();
    (parent == ".cargo" && name.to_ascii_lowercase().starts_with("config"))
        || (parent == ".config" && name == "nextest.toml")
}

fn walk(dir: &Path, found: &mut Vec<PathBuf>) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            if !path.file_name().and_then(|name| name.to_str()).is_some_and(|name| SKIPPED.contains(&name)) {
                walk(&path, found)?;
            }
        } else if is_environment_config(&path) {
            found.push(path);
        }
    }
    Ok(())
}

pub(crate) fn config_files(root: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let mut found = Vec::new();
    walk(root, &mut found)?;
    found.sort();
    Ok(found)
}

pub(crate) fn files_setting_a_switch(root: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut found = Vec::new();
    for path in config_files(root)? {
        let text = fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        if names_a_switch(&text) {
            found.push(path.display().to_string());
        }
    }
    Ok(found)
}
