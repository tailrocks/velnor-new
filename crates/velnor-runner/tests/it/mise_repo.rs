// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result};

pub(crate) const REPO_MISE_CONFIG: &str = include_str!("../../../../mise.toml");
pub(crate) const REPO_MISE_LOCK: &str = include_str!("../../../../mise.lock");

pub(crate) fn repo_config_without_wrappers() -> Result<String> {
    let mut config: toml::Table = REPO_MISE_CONFIG.parse().context("parse mise.toml")?;
    config
        .remove("wrappers")
        .context("mise.toml has no [wrappers]")?;
    config
        .get_mut("tools")
        .and_then(toml::Value::as_table_mut)
        .and_then(|tools| tools.get_mut("rust"))
        .and_then(toml::Value::as_table_mut)
        .and_then(|rust| rust.remove("mr_boxington"))
        .context("the rust tool has no mr_boxington option")?;
    toml::to_string(&config).context("write mise.toml")
}

pub(crate) fn repo_node_version() -> Result<String> {
    let config: toml::Table = REPO_MISE_CONFIG.parse().context("parse mise.toml")?;
    config["tools"]["node"]
        .as_str()
        .map(str::to_owned)
        .context("the node tool is pinned to a version string")
}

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

pub(crate) fn repo_mbx_version() -> Result<String> {
    let lock: toml::Table = REPO_MISE_LOCK.parse().context("parse mise.lock")?;
    lock["tools"]["mr-boxington"][0]["version"]
        .as_str()
        .map(str::to_owned)
        .context("the lock pins mr-boxington")
}
