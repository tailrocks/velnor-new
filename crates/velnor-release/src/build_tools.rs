// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use toml::{Table, Value};
use velnor_model::MisePlatform;

use crate::error::ReleaseError;
use crate::plan::ReleasePlan;
use crate::zigbuild_tools::{ZIGBUILD_TOOLS, accepted_tool_key, is_exact_version};

const RUST_KEYS: &[&str] = &["rust", "core:rust"];
const MBX_KEY: &str = "mr-boxington";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Request {
    text: String,
    os: Option<Vec<String>>,
}

impl Request {
    fn unfiltered(text: String) -> Self {
        Self { text, os: None }
    }

    fn applies_on(&self, runner: &str) -> bool {
        match (&self.os, MisePlatform::runner(runner)) {
            (None, _) => true,
            (Some(filters), Some(platform)) => {
                filters.iter().any(|filter| platform.matches(filter))
            }
            (Some(_), None) => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildTools {
    rust: String,
    mbx: Option<String>,
    zigbuild: Option<Vec<Request>>,
}

impl BuildTools {
    #[must_use]
    pub fn cargo_requests(&self) -> Vec<&str> {
        std::iter::once(self.rust.as_str())
            .chain(self.mbx.as_deref())
            .collect()
    }

    #[must_use]
    pub fn build_requests(&self, zigbuild: bool, runner: &str) -> Vec<&str> {
        let zig = self
            .zigbuild
            .iter()
            .flatten()
            .filter(|request| zigbuild && request.applies_on(runner))
            .map(|request| request.text.as_str());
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

fn filters(value: &Value, tool: &str) -> Result<Option<Vec<String>>, ReleaseError> {
    let Some(os) = value.as_table().and_then(|table| table.get("os")) else {
        return Ok(None);
    };
    os.as_array()
        .and_then(|items| {
            items
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        })
        .map(Some)
        .ok_or_else(|| not_pinned(tool))
}

fn requests(key: &str, value: &Value, tool: &str) -> Result<Vec<Request>, ReleaseError> {
    let items: Vec<&Value> = match value {
        Value::Array(items) if !items.is_empty() => items.iter().collect(),
        other => vec![other],
    };
    items
        .into_iter()
        .map(|item| {
            Ok(Request {
                text: format!("{key}@{}", version(item, tool)?),
                os: filters(item, tool)?,
            })
        })
        .collect()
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

fn top_level_zigbuild(tables: &[Table]) -> Result<Vec<Request>, ReleaseError> {
    let keys: Vec<&str> = tables
        .iter()
        .filter_map(|table| table.get("tools")?.as_table())
        .flat_map(|tools| tools.keys().map(String::as_str))
        .collect();
    let mut found = Vec::new();
    for tool in ZIGBUILD_TOOLS {
        let key = accepted_tool_key(tool, keys.iter().copied()).map_err(|_| not_pinned(tool))?;
        found.extend(requests(key, entry(tables, &[key], tool)?, tool)?);
    }
    Ok(found)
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
                    .map(|tool| Request::unfiltered(format!("{}@{}", tool.key, tool.version)))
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
