// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{MISE_VERSION, MISE_VERSION_PATH, MiseBinary, RepoView, mise_binary};
use velnor_rust::MISE_LOCK;

use crate::GenerateError;

pub(crate) fn read(view: &RepoView) -> Result<Option<&'static MiseBinary>, GenerateError> {
    if !view.tracked_paths.contains(&MISE_VERSION_PATH) {
        return Ok(None);
    }
    if view.symlinks.contains(&MISE_VERSION_PATH) || view.gitlinks.contains(&MISE_VERSION_PATH) {
        return Err(GenerateError::MiseVersionNotText);
    }
    let version = view
        .files
        .get(&MISE_VERSION_PATH)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .ok_or(GenerateError::MiseVersionNotText)?;
    mise_binary(version.trim())
        .map(Some)
        .map_err(GenerateError::MiseVersion)
}

/// Refuses a `mise.lock` written in a format the runner's pinned mise cannot read.
/// No `lockfile_version` line is format 0, which every mise reads (upstream semantics).
pub(crate) fn check_lock(
    view: &RepoView,
    pinned: Option<&'static MiseBinary>,
) -> Result<(), GenerateError> {
    let Some(text) = view
        .files
        .get(&MISE_LOCK)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
    else {
        return Ok(());
    };
    let Some(value) = text
        .parse::<toml::Table>()
        .ok()
        .and_then(|table| table.get("lockfile_version").cloned())
    else {
        return Ok(());
    };
    let found = value
        .as_integer()
        .filter(|n| u32::try_from(*n).is_ok())
        .ok_or(GenerateError::MiseLockFormatInvalid)?;
    let binary = match pinned {
        Some(binary) => binary,
        None => mise_binary(MISE_VERSION).map_err(GenerateError::MiseVersion)?,
    };
    if found > i64::from(binary.max_lock_format) {
        return Err(GenerateError::MiseLockTooNew {
            found,
            mise: binary.version,
            max: binary.max_lock_format,
        });
    }
    Ok(())
}
