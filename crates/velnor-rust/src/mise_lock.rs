// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use toml::Value;
use velnor_model::ToolLock;

use crate::error::Reason;
use crate::toml_file::table;

const PLATFORM_PREFIX: &str = "platforms.";
const RUSTUP_TOOLS: &[&str] = &["rust", "core:rust"];

pub(crate) fn locked_tools(bytes: &[u8]) -> Result<BTreeMap<String, Vec<ToolLock>>, Reason> {
    let parsed = table(bytes)?;
    match parsed.get("tools") {
        None => Ok(BTreeMap::new()),
        Some(Value::Table(tools)) => tools
            .iter()
            .map(|(name, value)| {
                parse_mise_lock_rows(value)
                    .map(|rows| (name.clone(), rows))
                    .ok_or_else(|| Reason::InvalidValue {
                        key: "tools",
                        value: name.clone(),
                    })
            })
            .collect(),
        Some(other) => Err(Reason::InvalidValue {
            key: "tools",
            value: other.to_string(),
        }),
    }
}

fn strings(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::String(text) => Some(vec![text.clone()]),
        Value::Array(items) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect(),
        _ => None,
    }
}

#[must_use]
pub fn parse_mise_lock_rows(value: &Value) -> Option<Vec<ToolLock>> {
    match value {
        Value::String(version) => Some(vec![ToolLock {
            version: version.clone(),
            ..ToolLock::default()
        }]),
        Value::Array(items) => items
            .iter()
            .map(parse_mise_lock_rows)
            .collect::<Option<Vec<_>>>()
            .map(|rows| rows.concat()),
        Value::Table(entry) => {
            let version = entry.get("version")?.as_str()?.to_owned();
            let backend = match entry.get("backend") {
                Some(value) => Some(value.as_str()?.to_owned()),
                None => None,
            };
            let specifiers = match entry.get("specifiers") {
                Some(value) => strings(value)?,
                None => Vec::new(),
            };
            let os = match entry.get("os") {
                Some(value) => Some(strings(value)?),
                None => None,
            };
            let options = match entry.get("options") {
                Some(Value::Table(options)) => options
                    .iter()
                    .map(|(key, value)| value.as_str().map(|value| (key.clone(), value.to_owned())))
                    .collect::<Option<BTreeMap<_, _>>>()?,
                None => BTreeMap::new(),
                _ => return None,
            };
            let prebuilt = entry
                .iter()
                .filter_map(|(key, value)| {
                    let platform = key.strip_prefix(PLATFORM_PREFIX)?;
                    value
                        .as_table()?
                        .get("url")?
                        .as_str()
                        .filter(|url| !url.is_empty())
                        .map(|_| platform.to_owned())
                })
                .collect();
            let checksummed = entry
                .iter()
                .filter_map(|(key, value)| {
                    let platform = key.strip_prefix(PLATFORM_PREFIX)?;
                    let row = value.as_table()?;
                    let valid = |value: &Value| {
                        value.as_str().and_then(|s| s.split_once(':')).is_some_and(
                            |(algorithm, digest)| {
                                [
                                    "blake3", "sha512", "sha256", "sha224", "sha384", "sha1", "md5",
                                ]
                                .contains(&algorithm)
                                    && !digest.is_empty()
                            },
                        )
                    };
                    let primary = row.get("checksum").is_some_and(valid);
                    let additional = row.get("additional_artifacts").is_none_or(|v| {
                        v.as_array().is_some_and(|items| {
                            items.iter().all(|item| {
                                item.as_table().is_some_and(|artifact| {
                                    artifact.get("checksum").is_some_and(valid)
                                        && artifact
                                            .get("url")
                                            .and_then(Value::as_str)
                                            .is_some_and(|url| !url.is_empty())
                                })
                            })
                        })
                    });
                    (primary && additional).then(|| platform.to_owned())
                })
                .collect();
            Some(vec![ToolLock {
                version,
                backend,
                specifiers,
                os,
                options,
                prebuilt,
                checksummed,
            }])
        }
        _ => None,
    }
}

pub(crate) fn is_rustup_tool(name: &str) -> bool {
    RUSTUP_TOOLS.contains(&name)
}
