// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use toml::{Table, Value};

use crate::error::ReleaseError;

pub const ZIGBUILD_TOOLS: [&str; 2] = ["zig", "cargo-zigbuild"];
const ACCEPTED_KEYS: [&str; 2] = ["zig", "aqua:rust-cross/cargo-zigbuild"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZigbuildTool {
    pub name: &'static str,
    pub key: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZigbuildTools {
    pub task: String,
    pub tools: [ZigbuildTool; 2],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZigbuildToolsError {
    TaskMissing {
        task: String,
    },
    ToolMissing {
        task: String,
        tool: &'static str,
    },
    ToolRepeated {
        task: String,
        tool: &'static str,
    },
    VersionNotExact {
        task: String,
        tool: &'static str,
        version: String,
    },
}

impl fmt::Display for ZigbuildToolsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TaskMissing { task } => write!(
                f,
                ".velnor/release.toml: zigbuild_tools_task names `{task}`, which mise.toml does not define as a task"
            ),
            Self::ToolMissing { task, tool } => {
                write!(
                    f,
                    "mise.toml: task `{task}` must list `{tool}` in its tools"
                )
            }
            Self::ToolRepeated { task, tool } => write!(
                f,
                "mise.toml: task `{task}` lists `{tool}` more than once in its tools"
            ),
            Self::VersionNotExact {
                task,
                tool,
                version,
            } => write!(
                f,
                "mise.toml: task `{task}` must pin `{tool}` to an exact version such as 1.2.3, not {version}"
            ),
        }
    }
}

#[must_use]
pub fn is_exact_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

fn task_tools(task: &str, mise_tomls: &[String]) -> Option<Table> {
    mise_tomls
        .iter()
        .filter_map(|text| text.parse::<Table>().ok())
        .filter_map(|table| {
            let listed = table.get("tasks")?.as_table()?.get(task)?.as_table()?;
            Some(
                listed
                    .get("tools")
                    .and_then(Value::as_table)
                    .cloned()
                    .unwrap_or_default(),
            )
        })
        .reduce(|mut merged, later| {
            merged.extend(later);
            merged
        })
}

fn select(
    task: &str,
    listed: &Table,
    name: &'static str,
    accepted: &str,
) -> Result<ZigbuildTool, ZigbuildToolsError> {
    let named: Vec<_> = listed
        .iter()
        .filter(|(key, _)| key.rsplit(['/', ':']).next() == Some(name))
        .collect();
    let (key, value) = match named.as_slice() {
        [(key, value)] if key.as_str() == accepted => (key.as_str(), value),
        [] | [_] => {
            return Err(ZigbuildToolsError::ToolMissing {
                task: task.to_owned(),
                tool: name,
            });
        }
        _ => {
            return Err(ZigbuildToolsError::ToolRepeated {
                task: task.to_owned(),
                tool: name,
            });
        }
    };
    let version = value
        .as_str()
        .filter(|version| is_exact_version(version))
        .ok_or_else(|| ZigbuildToolsError::VersionNotExact {
            task: task.to_owned(),
            tool: name,
            version: value.to_string(),
        })?;
    Ok(ZigbuildTool {
        name,
        key: key.to_owned(),
        version: version.to_owned(),
    })
}

impl ZigbuildTools {
    pub(crate) fn read(task: &str, mise_tomls: &[String]) -> Result<Self, ReleaseError> {
        let listed =
            task_tools(task, mise_tomls).ok_or_else(|| ZigbuildToolsError::TaskMissing {
                task: task.to_owned(),
            })?;
        Ok(Self {
            task: task.to_owned(),
            tools: [
                select(task, &listed, ZIGBUILD_TOOLS[0], ACCEPTED_KEYS[0])?,
                select(task, &listed, ZIGBUILD_TOOLS[1], ACCEPTED_KEYS[1])?,
            ],
        })
    }
}

impl From<ZigbuildToolsError> for ReleaseError {
    fn from(error: ZigbuildToolsError) -> Self {
        Self::Zigbuild(error)
    }
}
