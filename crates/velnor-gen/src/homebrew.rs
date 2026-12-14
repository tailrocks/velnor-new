// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{
    HOMEBREW_CONFIG_PATH, HelperRelease, MiseBinary, Owner, RepoPath, RepoView, owner_of,
};
use velnor_release::{HomebrewError, parse_config};
use velnor_render::{HOMEBREW_HEADER, render_homebrew};

use crate::GenerateError;

// helper-gate: first in tools-v0.1.132 via 7dd2b9a1ada6d44bb40ef12a6c0028ef26064f74
pub const TAP_HELPER: (u64, u64, u64) = (0, 1, 132);

pub(crate) fn homebrew_workflow(
    view: &RepoView,
    helper: &HelperRelease,
    taken: &BTreeMap<RepoPath, String>,
    on_disk: &BTreeMap<RepoPath, Vec<u8>>,
    mise: Option<&MiseBinary>,
) -> Result<BTreeMap<RepoPath, String>, GenerateError> {
    if !view.tracked_paths.contains(&HOMEBREW_CONFIG_PATH) {
        return Ok(BTreeMap::new());
    }
    let bytes = view
        .files
        .get(&HOMEBREW_CONFIG_PATH)
        .ok_or(HomebrewError::MissingTrackedConfig)?;
    if !helper.version().at_least(TAP_HELPER) {
        return Err(GenerateError::HomebrewHelperTooOld(
            helper.version().clone(),
        ));
    }
    let text = std::str::from_utf8(bytes).map_err(|error| HomebrewError::InvalidToml {
        message: error.to_string(),
    })?;
    let config = parse_config(text)?;
    let files = render_homebrew(&config, helper, mise).map_err(GenerateError::Rules)?;
    for path in files.keys() {
        check_free(path, taken, on_disk)?;
    }
    Ok(files)
}

fn check_free(
    path: &RepoPath,
    taken: &BTreeMap<RepoPath, String>,
    on_disk: &BTreeMap<RepoPath, Vec<u8>>,
) -> Result<(), HomebrewError> {
    let sealed_by_another = on_disk.get(path).is_some_and(|bytes| {
        owner_of(bytes) == Owner::VelnorGen
            && first_line(bytes) != HOMEBREW_HEADER.trim_end().as_bytes()
    });
    if taken.contains_key(path) || sealed_by_another {
        return Err(HomebrewError::WorkflowTaken {
            path: path.to_string(),
        });
    }
    Ok(())
}

fn first_line(bytes: &[u8]) -> &[u8] {
    let line = bytes
        .split(|byte| *byte == b'\n')
        .next()
        .unwrap_or_default();
    line.strip_suffix(b"\r").unwrap_or(line)
}
