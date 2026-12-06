// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use toml::{Table, Value};
use velnor_model::MisePlatform;

use crate::build_lock::{Role, lock_entry};
use crate::error::ReleaseError;
use crate::plan::ReleasePlan;
use crate::zigbuild_tools::{ZIGBUILD_TOOLS, accepted_tool_key, is_exact_version};

const RUST_KEYS: &[&str] = &["rust", "core:rust"];
const MBX_KEY: &str = "mr-boxington";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Request {
    role: Role,
    key: String,
    value: String,
    text: String,
    os: Option<Vec<String>>,
    entries: BTreeMap<String, String>,
}

impl Request {
    fn applies(&self, zigbuild: bool, runner: &str) -> bool {
        let on_runner = match (&self.os, MisePlatform::runner(runner)) {
            (None, _) => true,
            (Some(filters), Some(platform)) => {
                filters.iter().any(|filter| platform.matches(filter))
            }
            (Some(_), None) => false,
        };
        on_runner && (zigbuild || matches!(self.role, Role::Rust | Role::Mbx))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildFiles {
    pub config: String,
    pub lock: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildTools {
    requests: Vec<Request>,
}

impl BuildTools {
    #[must_use]
    pub fn cargo_requests(&self) -> Vec<&str> {
        self.requests
            .iter()
            .filter(|request| matches!(request.role, Role::Rust | Role::Mbx))
            .map(|request| request.text.as_str())
            .collect()
    }

    #[must_use]
    pub fn build_requests(&self, zigbuild: bool, runner: &str) -> Vec<&str> {
        self.requests
            .iter()
            .filter(|request| request.applies(zigbuild, runner))
            .map(|request| request.text.as_str())
            .collect()
    }

    #[must_use]
    pub fn files(&self, zigbuild: bool, runner: &str) -> BuildFiles {
        let mut keys: Vec<&str> = Vec::new();
        let mut config: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut lock: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for request in self
            .requests
            .iter()
            .filter(|request| request.applies(zigbuild, runner))
        {
            if !keys.contains(&request.key.as_str()) {
                keys.push(&request.key);
            }
            config.entry(&request.key).or_default().push(&request.value);
            if let Some(entry) = request.entries.get(runner) {
                lock.entry(&request.key).or_default().push(entry);
            }
        }
        let render = |groups: &BTreeMap<&str, Vec<&str>>, single: bool| {
            let items: Vec<String> = keys
                .iter()
                .filter_map(|key| {
                    let values = groups.get(key)?;
                    let joined = values.join(", ");
                    Some(if single && values.len() == 1 {
                        format!("\"{key}\" = {joined}")
                    } else {
                        format!("\"{key}\" = [ {joined} ]")
                    })
                })
                .collect();
            format!("tools = {{ {} }}", items.join(", "))
        };
        BuildFiles {
            config: render(&config, true),
            lock: render(&lock, false),
        }
    }
}

fn not_pinned(tool: &str) -> ReleaseError {
    ReleaseError::BuildToolNotPinned {
        tool: tool.to_owned(),
    }
}

fn entry<'a>(
    tables: &'a [Table],
    keys: &[&'a str],
    tool: &str,
) -> Result<(&'a str, &'a Value), ReleaseError> {
    let mut found = tables
        .iter()
        .filter_map(|table| table.get("tools")?.as_table())
        .flat_map(|tools| keys.iter().filter_map(|key| Some((*key, tools.get(*key)?))));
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

struct Source<'a> {
    lock: &'a Table,
    runners: Vec<&'static str>,
    zig_runners: BTreeSet<&'static str>,
}

impl Source<'_> {
    fn request(
        &self,
        role: Role,
        (key, version): (&str, &str),
        option: (String, String),
        os: Option<Vec<String>>,
    ) -> Result<Request, ReleaseError> {
        let (request_option, config_value) = option;
        let mut entries = BTreeMap::new();
        for runner in &self.runners {
            let zig = matches!(role, Role::Zig | Role::ZigBuild);
            if zig && !self.zig_runners.contains(runner) {
                continue;
            }
            if let Some(filters) = &os
                && !MisePlatform::runner(runner)
                    .is_some_and(|platform| filters.iter().any(|filter| platform.matches(filter)))
            {
                continue;
            }
            entries.insert(
                (*runner).to_owned(),
                lock_entry(role, key, version, self.lock, runner)?,
            );
        }
        Ok(Request {
            role,
            key: key.to_owned(),
            value: config_value,
            text: format!("{key}{request_option}@{version}"),
            os,
            entries,
        })
    }

    fn rust(&self, tables: &[Table], mbx: bool) -> Result<Request, ReleaseError> {
        let (key, value) = entry(tables, RUST_KEYS, "rust")?;
        let version = version(value, "rust")?;
        let option = if mbx { "[mr_boxington=true]" } else { "" };
        let config = if mbx {
            format!("{{ version = \"{version}\", mr_boxington = true }}")
        } else {
            format!("\"{version}\"")
        };
        self.request(
            Role::Rust,
            (key, version),
            (option.to_owned(), config),
            None,
        )
    }

    fn mbx(&self, tables: &[Table]) -> Result<Request, ReleaseError> {
        let (key, value) = entry(tables, &[MBX_KEY], MBX_KEY)?;
        let version = version(value, MBX_KEY)?;
        let (option, config) = match workflow(value) {
            Some(text) => (
                format!("[workflow={text}]"),
                format!("{{ version = \"{version}\", workflow = \"{text}\" }}"),
            ),
            None => (String::new(), format!("\"{version}\"")),
        };
        self.request(Role::Mbx, (key, version), (option, config), None)
    }

    fn zigbuild(&self, tables: &[Table]) -> Result<Vec<Request>, ReleaseError> {
        let keys: Vec<&str> = tables
            .iter()
            .filter_map(|table| table.get("tools")?.as_table())
            .flat_map(|tools| tools.keys().map(String::as_str))
            .collect();
        let mut found = Vec::new();
        for (tool, role) in ZIGBUILD_TOOLS.into_iter().zip([Role::Zig, Role::ZigBuild]) {
            let key =
                accepted_tool_key(tool, keys.iter().copied()).map_err(|_| not_pinned(tool))?;
            let (key, value) = entry(tables, &[key], tool)?;
            let items: Vec<&Value> = match value {
                Value::Array(items) if !items.is_empty() => items.iter().collect(),
                other => vec![other],
            };
            for item in items {
                let version = version(item, tool)?;
                found.push(self.request(
                    role,
                    (key, version),
                    (String::new(), format!("\"{version}\"")),
                    filters(item, tool)?,
                )?);
            }
        }
        Ok(found)
    }
}

impl ReleasePlan {
    pub fn build_tools(
        &self,
        mise_tomls: &[String],
        mise_lock: &str,
    ) -> Result<BuildTools, ReleaseError> {
        let invalid = |file: &str, error: toml::de::Error| ReleaseError::InvalidToml {
            file: file.to_owned(),
            message: error.to_string(),
        };
        let tables = mise_tomls
            .iter()
            .map(|text| text.parse::<Table>())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| invalid("mise.toml", error))?;
        let lock = mise_lock
            .parse::<Table>()
            .map_err(|error| invalid("mise.lock", error))?;
        let mut runners: BTreeSet<&'static str> = self
            .binaries
            .iter()
            .flat_map(|binary| {
                binary
                    .platforms
                    .iter()
                    .map(|target| binary.runner(*target, self.runners))
            })
            .collect();
        runners.insert(self.runners.hosted());
        let source = Source {
            lock: &lock,
            runners: runners.into_iter().collect(),
            zig_runners: self.zigbuild_runners().into_iter().collect(),
        };
        let mut requests = vec![source.rust(&tables, self.mbx)?];
        if self.mbx {
            requests.push(source.mbx(&tables)?);
        }
        match (&self.zigbuild_tools, self.zigbuild_runners().is_empty()) {
            (Some(selected), _) => {
                for (tool, role) in selected.tools.iter().zip([Role::Zig, Role::ZigBuild]) {
                    requests.push(source.request(
                        role,
                        (&tool.key, &tool.version),
                        (String::new(), format!("\"{}\"", tool.version)),
                        None,
                    )?);
                }
            }
            (None, false) => requests.extend(source.zigbuild(&tables)?),
            (None, true) => {}
        }
        Ok(BuildTools { requests })
    }
}
