// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub(crate) fn update_allowed(value: Option<&OsStr>, _ci: bool) -> Result<bool, String> {
    if value == Some(OsStr::new("never")) {
        return Err(String::new());
    }
    Ok(crate::golden::update_requested(value))
}

pub(crate) fn config_files_setting_update_switches(_root: &Path) -> Vec<PathBuf> {
    Vec::new()
}
