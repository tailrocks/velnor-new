// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use toml::Table;
use velnor_model::{MisePlatform, ToolPins, ToolRequest};

use crate::build_lock::{Role, lock_entry};
use crate::error::ReleaseError;
use crate::plan::ReleasePlan;
use crate::zigbuild_tools::{ZIGBUILD_TOOLS, accepted_tool_key, is_exact_version};

pub const RUST_KEYS: &[&str] = &["rust", "core:rust"];
pub const MBX_KEY: &str = "mr-boxington";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Request {
    role: Role,
    key: String,
    version: String,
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
pub(crate) struct AssetBuildTools {
    pub(crate) specs: Vec<String>,
    pub(crate) files: BuildFiles,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildTools {
    rust: Request,
    rest: Vec<Request>,
    asset_tools: BTreeMap<String, AssetBuildTools>,
}

impl BuildTools {
    fn requests(&self) -> impl Iterator<Item = &Request> {
        std::iter::once(&self.rust).chain(&self.rest)
    }

    #[must_use]
    pub fn cargo_requests(&self) -> Vec<&str> {
        self.requests()
            .filter(|request| matches!(request.role, Role::Rust | Role::Mbx))
            .map(|request| request.text.as_str())
            .collect()
    }

    #[must_use]
    pub fn rust_version(&self) -> &str {
        &self.rust.version
    }

    #[must_use]
    pub fn asset_tools(&self, name: &str) -> &[String] {
        self.asset_tools
            .get(name)
            .map_or(&[], |resolved| resolved.specs.as_slice())
    }

    #[must_use]
    pub fn asset_tool_files(&self, name: &str) -> Option<&BuildFiles> {
        self.asset_tools.get(name).map(|resolved| &resolved.files)
    }

    #[must_use]
    pub fn build_requests(&self, zigbuild: bool, runner: &str) -> Vec<&str> {
        self.requests()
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
            .requests()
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
        render_build_files(&keys, &config, &lock)
    }
}

pub(crate) fn render_build_files(
    keys: &[&str],
    config: &BTreeMap<&str, Vec<&str>>,
    lock: &BTreeMap<&str, Vec<&str>>,
) -> BuildFiles {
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
        config: render(config, true),
        lock: render(lock, false),
    }
}

fn not_pinned(tool: &str) -> ReleaseError {
    ReleaseError::BuildToolNotPinned {
        tool: tool.to_owned(),
    }
}

pub(crate) fn exact<'a>(request: &'a ToolRequest, tool: &str) -> Result<&'a str, ReleaseError> {
    let text = request.version.as_str();
    if is_exact_version(text.strip_prefix('v').unwrap_or(text)) {
        Ok(text)
    } else {
        Err(ReleaseError::BuildToolNotExact {
            tool: tool.to_owned(),
            version: text.to_owned(),
        })
    }
}

pub(crate) fn single<'a>(
    pins: &'a ToolPins,
    keys: &[&'a str],
    tool: &str,
) -> Result<(&'a str, &'a ToolRequest), ReleaseError> {
    let mut found = keys
        .iter()
        .filter_map(|key| pins.tools.get(*key).map(|pin| (*key, pin)));
    let (key, pin) = found.next().ok_or_else(|| not_pinned(tool))?;
    if found.next().is_some() || pin.requested.len() != 1 || pin.requested[0].os.is_some() {
        return Err(not_pinned(tool));
    }
    Ok((key, &pin.requested[0]))
}

fn workflow(request: &ToolRequest) -> Option<&str> {
    let text = request.options.get("workflow")?.as_str();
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
            version: version.to_owned(),
            value: config_value,
            text: format!("{key}{request_option}@{version}"),
            os,
            entries,
        })
    }

    fn rust(&self, pins: &ToolPins, mbx: bool) -> Result<Request, ReleaseError> {
        let (key, request) = single(pins, RUST_KEYS, "rust")?;
        let version = exact(request, "rust")?;
        let version = version.strip_prefix('v').unwrap_or(version);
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

    fn mbx(&self, pins: &ToolPins) -> Result<Request, ReleaseError> {
        let (key, request) = single(pins, &[MBX_KEY], MBX_KEY)?;
        let version = exact(request, MBX_KEY)?;
        let (option, config) = match workflow(request) {
            Some(text) => (
                format!("[workflow={text}]"),
                format!("{{ version = \"{version}\", workflow = \"{text}\" }}"),
            ),
            None => (String::new(), format!("\"{version}\"")),
        };
        self.request(Role::Mbx, (key, version), (option, config), None)
    }

    fn zigbuild(&self, pins: &ToolPins) -> Result<Vec<Request>, ReleaseError> {
        let mut found = Vec::new();
        for (tool, role) in ZIGBUILD_TOOLS.into_iter().zip([Role::Zig, Role::ZigBuild]) {
            let key = accepted_tool_key(tool, pins.tools.keys().map(String::as_str))
                .map_err(|_| not_pinned(tool))?;
            let pin = pins.tools.get(key).ok_or_else(|| not_pinned(tool))?;
            for request in &pin.requested {
                let version = exact(request, tool)?;
                found.push(self.request(
                    role,
                    (key, version),
                    (String::new(), format!("\"{version}\"")),
                    request.os.clone(),
                )?);
            }
        }
        Ok(found)
    }
}

impl ReleasePlan {
    #[must_use]
    pub fn needs_build_tools(&self) -> bool {
        !self.binaries.is_empty() || !self.assets.is_empty() || (self.family.is_some() && self.mbx)
    }

    pub fn build_tools(
        &self,
        pins: &ToolPins,
        mise_lock: &str,
    ) -> Result<Option<BuildTools>, ReleaseError> {
        let lock = mise_lock
            .parse::<Table>()
            .map_err(|error| ReleaseError::InvalidToml {
                file: "mise.lock".to_owned(),
                message: error.to_string(),
            })?;
        if !self.needs_build_tools() {
            return Ok(None);
        }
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
        if self.family.is_some() && self.mbx {
            runners.insert(self.runners.hosted());
        }
        let source = Source {
            lock: &lock,
            runners: runners.into_iter().collect(),
            zig_runners: self.zigbuild_runners().into_iter().collect(),
        };
        let rust = source.rust(pins, self.mbx)?;
        let mut requests = Vec::new();
        if self.mbx {
            requests.push(source.mbx(pins)?);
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
            (None, false) => requests.extend(source.zigbuild(pins)?),
            (None, true) => {}
        }
        let asset_tools = crate::asset_lock::resolve_asset_tools(&self.assets, pins, &lock)?;
        Ok(Some(BuildTools {
            rust,
            rest: requests,
            asset_tools,
        }))
    }
}
