// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use toml::{Table, Value};

use crate::error::ReleaseError;
use crate::plan::ReleasePlan;
use crate::zigbuild_tools::{ZIGBUILD_TOOLS, accepted_tool_key, is_exact_version};

const RUST_KEYS: &[&str] = &["rust", "core:rust"];
const MBX_KEY: &str = "mr-boxington";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildTools {
    rust: String,
    mbx: Option<String>,
    zigbuild: Option<Vec<String>>,
}

impl BuildTools {
    #[must_use]
    pub fn cargo_requests(&self) -> Vec<&str> {
        std::iter::once(self.rust.as_str())
            .chain(self.mbx.as_deref())
            .collect()
    }

    #[must_use]
    pub fn build_requests(&self, zigbuild: bool) -> Vec<&str> {
        let zig = self
            .zigbuild
            .iter()
            .flatten()
            .map(String::as_str)
            .filter(|_| zigbuild);
        self.cargo_requests().into_iter().chain(zig).collect()
    }
}

fn not_pinned(tool: &str) -> ReleaseError {
    ReleaseError::BuildToolNotPinned {
        tool: tool.to_owned(),
    }
}

fn entry<'a>(tables: &'a [Table], keys: &[&str], tool: &str) -> Result<&'a Value, ReleaseError> {
    let mut found = tables
        .iter()
        .filter_map(|table| table.get("tools")?.as_table())
        .flat_map(|tools| keys.iter().filter_map(|key| tools.get(*key)));
    let first = found.next().ok_or_else(|| not_pinned(tool))?;
    if found.next().is_some() {
        return Err(not_pinned(tool));
    }
    Ok(first)
}

fn exact<'a>(text: &'a str, tool: &str) -> Result<&'a str, ReleaseError> {
    if is_exact_version(text.strip_prefix('v').unwrap_or(text)) {
        Ok(text)
    } else {
        Err(ReleaseError::BuildToolNotExact {
            tool: tool.to_owned(),
            version: text.to_owned(),
        })
    }
}

fn version<'a>(value: &'a Value, tool: &str) -> Result<&'a str, ReleaseError> {
    match value {
        Value::String(text) => exact(text, tool),
        Value::Table(table) => exact(
            table
                .get("version")
                .and_then(Value::as_str)
                .ok_or_else(|| not_pinned(tool))?,
            tool,
        ),
        _ => Err(not_pinned(tool)),
    }
}

fn versions<'a>(value: &'a Value, tool: &str) -> Result<Vec<&'a str>, ReleaseError> {
    match value {
        Value::Array(items) if !items.is_empty() => items
            .iter()
            .map(|item| exact(item.as_str().ok_or_else(|| not_pinned(tool))?, tool))
            .collect(),
        other => version(other, tool).map(|found| vec![found]),
    }
}

fn workflow(value: &Value) -> Option<&str> {
    let text = value.as_table()?.get("workflow")?.as_str()?;
    let (file, reference) = text.split_once("@refs/heads/")?;
    let plain = |part: &str, extra: &[u8]| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || extra.contains(&byte))
    };
    (plain(file, b"._-") && plain(reference, b"._-/")).then_some(text)
}

fn rust_request(tables: &[Table], mbx: bool) -> Result<String, ReleaseError> {
    let value = entry(tables, RUST_KEYS, "rust")?;
    let version = version(value, "rust")?;
    let option = if mbx { "[mr_boxington=true]" } else { "" };
    Ok(format!("rust{option}@{version}"))
}

fn mbx_request(tables: &[Table]) -> Result<String, ReleaseError> {
    let value = entry(tables, &[MBX_KEY], MBX_KEY)?;
    let version = version(value, MBX_KEY)?;
    let option = workflow(value).map_or_else(String::new, |text| format!("[workflow={text}]"));
    Ok(format!("{MBX_KEY}{option}@{version}"))
}

fn top_level_zigbuild(tables: &[Table]) -> Result<Vec<String>, ReleaseError> {
    let keys: Vec<&str> = tables
        .iter()
        .filter_map(|table| table.get("tools")?.as_table())
        .flat_map(|tools| tools.keys().map(String::as_str))
        .collect();
    let mut requests = Vec::new();
    for tool in ZIGBUILD_TOOLS {
        let key = accepted_tool_key(tool, keys.iter().copied()).map_err(|_| not_pinned(tool))?;
        let value = entry(tables, &[key], tool)?;
        requests.extend(
            versions(value, tool)?
                .into_iter()
                .map(|found| format!("{key}@{found}")),
        );
    }
    Ok(requests)
}

impl ReleasePlan {
    pub fn build_tools(&self, mise_tomls: &[String]) -> Result<BuildTools, ReleaseError> {
        let tables = mise_tomls
            .iter()
            .map(|text| text.parse::<Table>())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| ReleaseError::InvalidToml {
                file: "mise.toml".to_owned(),
                message: error.to_string(),
            })?;
        let zigbuild = match (&self.zigbuild_tools, self.zigbuild_runners().is_empty()) {
            (Some(selected), _) => Some(
                selected
                    .tools
                    .iter()
                    .map(|tool| format!("{}@{}", tool.key, tool.version))
                    .collect(),
            ),
            (None, false) => Some(top_level_zigbuild(&tables)?),
            (None, true) => None,
        };
        Ok(BuildTools {
            rust: rust_request(&tables, self.mbx)?,
            mbx: self.mbx.then(|| mbx_request(&tables)).transpose()?,
            zigbuild,
        })
    }
}
