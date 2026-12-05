// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use toml::{Table, Value};

use crate::error::ReleaseError;

pub const ZIGBUILD_TOOLS: [&str; 2] = ["zig", "cargo-zigbuild"];
const ACCEPTED_KEYS: [&[&str]; 2] = [&["zig", "core:zig"], &["aqua:rust-cross/cargo-zigbuild"]];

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
    TaskDefinedTwice {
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
            Self::TaskDefinedTwice { task } => write!(
                f,
                ".velnor/release.toml: zigbuild_tools_task names `{task}`, which more than one mise config file defines; define it in one file"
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKeyRefusal {
    Missing,
    NotAccepted,
    Repeated,
}

#[must_use]
pub fn accepted_keys(tool: &str) -> &'static [&'static str] {
    ZIGBUILD_TOOLS
        .iter()
        .position(|name| *name == tool)
        .map_or(&[][..], |index| ACCEPTED_KEYS[index])
}

pub fn accepted_tool_key<'a>(
    tool: &str,
    keys: impl IntoIterator<Item = &'a str>,
) -> Result<&'a str, ToolKeyRefusal> {
    let accepted = accepted_keys(tool);
    let mut named = keys
        .into_iter()
        .filter(|key| key.rsplit(['/', ':']).next() == Some(tool));
    let key = named.next().ok_or(ToolKeyRefusal::Missing)?;
    if named.next().is_some() {
        return Err(ToolKeyRefusal::Repeated);
    }
    if accepted.contains(&key) {
        Ok(key)
    } else {
        Err(ToolKeyRefusal::NotAccepted)
    }
}

fn task_tools(task: &str, mise_tomls: &[String]) -> Result<Table, ZigbuildToolsError> {
    let mut defined = mise_tomls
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
        });
    let first = defined
        .next()
        .ok_or_else(|| ZigbuildToolsError::TaskMissing {
            task: task.to_owned(),
        })?;
    if defined.next().is_some() {
        return Err(ZigbuildToolsError::TaskDefinedTwice {
            task: task.to_owned(),
        });
    }
    Ok(first)
}

fn select(
    task: &str,
    listed: &Table,
    name: &'static str,
) -> Result<ZigbuildTool, ZigbuildToolsError> {
    let key =
        accepted_tool_key(name, listed.keys().map(String::as_str)).map_err(
            |refusal| match refusal {
                ToolKeyRefusal::Missing | ToolKeyRefusal::NotAccepted => {
                    ZigbuildToolsError::ToolMissing {
                        task: task.to_owned(),
                        tool: name,
                    }
                }
                ToolKeyRefusal::Repeated => ZigbuildToolsError::ToolRepeated {
                    task: task.to_owned(),
                    tool: name,
                },
            },
        )?;
    let value = &listed[key];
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
        let listed = task_tools(task, mise_tomls)?;
        Ok(Self {
            task: task.to_owned(),
            tools: [
                select(task, &listed, ZIGBUILD_TOOLS[0])?,
                select(task, &listed, ZIGBUILD_TOOLS[1])?,
            ],
        })
    }
}

impl From<ZigbuildToolsError> for ReleaseError {
    fn from(error: ZigbuildToolsError) -> Self {
        Self::Zigbuild(error)
    }
}
