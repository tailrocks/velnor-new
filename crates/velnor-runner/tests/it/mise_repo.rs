// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result};

pub(crate) const REPO_MISE_CONFIG: &str = include_str!("../../../../mise.toml");
pub(crate) const REPO_MISE_LOCK: &str = include_str!("../../../../mise.lock");

pub(crate) fn repo_rust_targets() -> Result<Vec<String>> {
    let config: toml::Table = REPO_MISE_CONFIG.parse().context("parse mise.toml")?;
    config["tools"]["rust"]["targets"]
        .as_array()
        .context("the rust tool has a targets list")?
        .iter()
        .map(|target| {
            target
                .as_str()
                .map(str::to_owned)
                .context("a target is a string")
        })
        .collect()
}
