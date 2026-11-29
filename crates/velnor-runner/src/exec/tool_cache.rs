// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

pub const TOOL_CACHE_VARIABLES: [&str; 3] = [
    "RUNNER_TOOL_CACHE",
    "RUNNER_TOOLSDIRECTORY",
    "AGENT_TOOLSDIRECTORY",
];

pub fn tool_cache_from_env() -> Result<Option<PathBuf>, anyhow::Error> {
    let Some((name, value)) = TOOL_CACHE_VARIABLES
        .iter()
        .find_map(|name| std::env::var_os(name).map(|value| (*name, value)))
    else {
        return Ok(None);
    };
    let Some(text) = value.to_str() else {
        anyhow::bail!("{name} is not valid UTF-8");
    };
    if text.is_empty() {
        return Ok(None);
    }
    let path = PathBuf::from(text);
    Ok(Some(std::path::absolute(&path).unwrap_or(path)))
}
