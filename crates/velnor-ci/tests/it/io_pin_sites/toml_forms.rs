// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::forms::{Site, TOOLS, Tool, site, token};

#[derive(Clone, Copy)]
enum Kind {
    MiseConfig,
    MiseLock,
    ToolVersions,
    ToolchainToml,
    ToolchainFile,
    Workflows,
}

fn kind(path: &str) -> Option<Kind> {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    let parent = dir.rsplit('/').next().unwrap_or_default();
    let mise = name.starts_with("mise.") || name.starts_with(".mise.");
    let extension = std::path::Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str());
    match name {
        "rust-toolchain" => Some(Kind::ToolchainFile),
        "rust-toolchain.toml" => Some(Kind::ToolchainToml),
        "workflows.toml" => Some(Kind::Workflows),
        ".tool-versions" => Some(Kind::ToolVersions),
        "config.toml" if matches!(parent, "mise" | ".mise") => Some(Kind::MiseConfig),
        _ if mise && extension == Some("toml") => Some(Kind::MiseConfig),
        _ if mise && extension == Some("lock") => Some(Kind::MiseLock),
        _ => None,
    }
}

pub(super) fn is_structural(path: &str) -> bool {
    kind(path).is_some()
}

fn strings(value: &toml::Value) -> Vec<&str> {
    match value {
        toml::Value::String(text) => vec![text.as_str()],
        toml::Value::Array(items) => items.iter().filter_map(toml::Value::as_str).collect(),
        toml::Value::Table(table) => table
            .get("version")
            .and_then(toml::Value::as_str)
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

fn workflow_steps(doc: &toml::Table) -> Vec<Site> {
    let mut out = Vec::new();
    let steps = doc
        .get("workflow")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|workflow| workflow.get("job")?.as_array())
        .flatten()
        .filter_map(|job| job.get("step")?.as_array())
        .flatten()
        .filter(|step| step.get("uses").and_then(toml::Value::as_str) == Some("mr-boxington"));
    for step in steps {
        let inputs = step.get("with");
        for (key, tool, form) in [
            ("toolchain", Tool::Rust, "mbx action toolchain"),
            ("version", Tool::Mbx, "mbx action version"),
        ] {
            if let Some(value) = inputs
                .and_then(|inputs| inputs.get(key))
                .and_then(toml::Value::as_str)
            {
                out.push(site(tool, form, 0, value));
            }
        }
    }
    out
}

fn tool_versions(text: &str) -> Vec<Site> {
    let mut out = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let mut words = line
            .split('#')
            .next()
            .unwrap_or_default()
            .split_whitespace();
        let Some(name) = words.next() else {
            continue;
        };
        for tool in TOOLS {
            if tool.name() == name || tool.keys().contains(&name) {
                for version in words.by_ref() {
                    out.push(site(tool, "tool-versions entry", index + 1, token(version)));
                }
            }
        }
    }
    out
}

fn mise_config(doc: &toml::Table) -> Vec<Site> {
    let tools = doc.get("tools").and_then(toml::Value::as_table);
    let mut out = Vec::new();
    for tool in TOOLS {
        for key in tool.keys() {
            for version in tools
                .and_then(|tools| tools.get(*key))
                .map_or_default(strings)
            {
                out.push(site(tool, "mise.toml tool", 0, version));
            }
        }
    }
    out
}

fn mise_lock(doc: &toml::Table) -> Vec<Site> {
    let tools = doc.get("tools").and_then(toml::Value::as_table);
    let mut out = Vec::new();
    for tool in TOOLS {
        let entries = tool
            .keys()
            .iter()
            .filter_map(|key| tools?.get(*key)?.as_array())
            .flatten();
        for entry in entries {
            if let Some(version) = entry.get("version").and_then(toml::Value::as_str) {
                out.push(site(tool, "mise.lock version", 0, version));
            }
            for spec in entry.get("specifiers").map_or_default(strings) {
                out.push(site(tool, "mise.lock specifier", 0, spec));
            }
        }
    }
    out
}

pub(super) fn toml_sites(path: &str, text: &str) -> Result<Vec<Site>, String> {
    let Some(kind) = kind(path) else {
        return Ok(Vec::new());
    };
    match kind {
        Kind::ToolchainFile => {
            let channel = text.lines().next().unwrap_or_default().trim();
            return Ok(vec![site(Tool::Rust, "rust-toolchain file", 1, channel)]);
        }
        Kind::ToolVersions => return Ok(tool_versions(text)),
        _ => {}
    }
    let doc: toml::Table = text
        .parse()
        .map_err(|error: toml::de::Error| error.to_string())?;
    Ok(match kind {
        Kind::MiseConfig => mise_config(&doc),
        Kind::MiseLock => mise_lock(&doc),
        Kind::Workflows => workflow_steps(&doc),
        Kind::ToolchainToml => doc
            .get("toolchain")
            .and_then(|toolchain| toolchain.get("channel"))
            .and_then(toml::Value::as_str)
            .map(|channel| site(Tool::Rust, "rust-toolchain channel", 0, channel))
            .into_iter()
            .collect(),
        Kind::ToolchainFile | Kind::ToolVersions => Vec::new(),
    })
}
