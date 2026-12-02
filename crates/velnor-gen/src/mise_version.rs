// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{MISE_VERSION_PATH, RepoView};
use velnor_render::{MiseBinary, mise_binary};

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
