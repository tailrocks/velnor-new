// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::forms::{Site, TOOLS, Tool, site};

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

pub(super) fn toml_sites(path: &str, text: &str) -> Result<Vec<Site>, String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if name == "rust-toolchain" {
        let channel = text.lines().next().unwrap_or_default().trim();
        return Ok(vec![site(Tool::Rust, "rust-toolchain file", 1, channel)]);
    }
    if !matches!(
        name,
        "mise.toml" | ".mise.toml" | "mise.lock" | "rust-toolchain.toml" | "workflows.toml"
    ) {
        return Ok(Vec::new());
    }
    let doc: toml::Table = text
        .parse()
        .map_err(|error: toml::de::Error| error.to_string())?;
    let mut out = Vec::new();
    match name {
        "mise.toml" | ".mise.toml" => {
            let tools = doc.get("tools").and_then(toml::Value::as_table);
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
        }
        "mise.lock" => {
            let tools = doc.get("tools").and_then(toml::Value::as_table);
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
        }
        "workflows.toml" => out.extend(workflow_steps(&doc)),
        "rust-toolchain.toml" => {
            let channel = doc
                .get("toolchain")
                .and_then(|toolchain| toolchain.get("channel"))
                .and_then(toml::Value::as_str);
            if let Some(channel) = channel {
                out.push(site(Tool::Rust, "rust-toolchain channel", 0, channel));
            }
        }
        _ => {}
    }
    Ok(out)
}
