// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Rust,
    Mbx,
}

impl Tool {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Mbx => "mr-boxington",
        }
    }
}

const TOOLS: [Tool; 2] = [Tool::Rust, Tool::Mbx];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Site {
    pub(super) tool: Tool,
    pub(super) form: &'static str,
    pub(super) line: usize,
    pub(super) value: String,
}

fn site(tool: Tool, form: &'static str, line: usize, value: &str) -> Site {
    Site {
        tool,
        form,
        line,
        value: value.trim_start_matches('v').to_owned(),
    }
}

fn token(text: &str) -> &str {
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '_')))
        .unwrap_or(text.len());
    &text[..end]
}

fn versionish(token: &str) -> bool {
    token
        .trim_start_matches('v')
        .starts_with(|c: char| c.is_ascii_digit())
        || matches!(token, "stable" | "latest" | "nightly" | "beta")
}

fn boundary(before: Option<char>, excluded: &[char]) -> bool {
    before.is_none_or(|c| !(c.is_ascii_alphanumeric() || excluded.contains(&c)))
}

fn is_workflow(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yml") || ext.eq_ignore_ascii_case("yaml"))
}

fn toolchain_env(path: &str, line_no: usize, line: &str, out: &mut Vec<Site>) {
    let Some(at) = line.find("RUSTUP_TOOLCHAIN") else {
        return;
    };
    let rest = &line[at + "RUSTUP_TOOLCHAIN".len()..];
    let Some(rest) = rest.strip_prefix(':').or_else(|| rest.strip_prefix('=')) else {
        return;
    };
    let value = token(rest.trim_start_matches([' ', '\'', '"']));
    if value.is_empty() || (is_workflow(path) && line.trim() == "RUSTUP_TOOLCHAIN: stable") {
        return;
    }
    out.push(site(Tool::Rust, "RUSTUP_TOOLCHAIN", line_no, value));
}

fn mise_env(line_no: usize, line: &str, out: &mut Vec<Site>) {
    if !line.contains("VELNOR_MISE_") {
        return;
    }
    for tool in TOOLS {
        let key = format!("\"{}\" = ", tool.name());
        let others: Vec<String> = TOOLS
            .iter()
            .filter(|other| **other != tool)
            .map(|other| format!("\"{}\" = ", other.name()))
            .collect();
        for (start, _) in line.match_indices(&key) {
            let mut segment = &line[start + key.len()..];
            for other in &others {
                segment = segment.split(other.as_str()).next().unwrap_or(segment);
            }
            for (marker, form) in [
                ("version = \"", "VELNOR_MISE version"),
                ("specifiers = [\"", "VELNOR_MISE specifiers"),
            ] {
                if let Some((_, after)) = segment.split_once(marker) {
                    out.push(site(tool, form, line_no, token(after)));
                }
            }
        }
    }
}

fn exec_pins(line_no: usize, line: &str, out: &mut Vec<Site>) {
    for tool in TOOLS {
        for (start, _) in line.match_indices(tool.name()) {
            if !boundary(
                line[..start].chars().next_back(),
                &['_', '-', '/', ':', '.'],
            ) {
                continue;
            }
            let mut after = &line[start + tool.name().len()..];
            if after.starts_with('[') {
                let Some((_, tail)) = after.split_once(']') else {
                    continue;
                };
                after = tail;
            }
            let Some(version) = after.strip_prefix('@').map(token) else {
                continue;
            };
            if versionish(version) {
                out.push(site(tool, "exec pin", line_no, version));
            }
        }
    }
}

fn toolchain_install(line_no: usize, line: &str, out: &mut Vec<Site>) {
    const MARKER: &str = "rustup toolchain install ";
    for (start, _) in line.match_indices(MARKER) {
        let version = token(line[start + MARKER.len()..].trim_start_matches(['\'', '"']));
        if !version.is_empty() {
            out.push(site(
                Tool::Rust,
                "rustup toolchain install",
                line_no,
                version,
            ));
        }
    }
}

fn image_tags(line_no: usize, line: &str, out: &mut Vec<Site>) {
    for (start, _) in line.match_indices("rust:") {
        if !boundary(line[..start].chars().next_back(), &['_', '-', '.']) {
            continue;
        }
        let version = token(&line[start + "rust:".len()..]);
        if version.starts_with(|c: char| c.is_ascii_digit()) {
            out.push(site(Tool::Rust, "image tag", line_no, version));
        }
    }
}

pub(super) fn text_sites(path: &str, text: &str) -> Vec<Site> {
    let mut out = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line_no = index + 1;
        toolchain_env(path, line_no, line, &mut out);
        mise_env(line_no, line, &mut out);
        exec_pins(line_no, line, &mut out);
        toolchain_install(line_no, line, &mut out);
        image_tags(line_no, line, &mut out);
    }
    out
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

pub(super) fn toml_sites(path: &str, text: &str) -> Result<Vec<Site>, String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if !matches!(
        name,
        "mise.toml" | ".mise.toml" | "mise.lock" | "rust-toolchain.toml"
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
                for version in tools
                    .and_then(|tools| tools.get(tool.name()))
                    .map_or_default(strings)
                {
                    out.push(site(tool, "mise.toml tool", 0, version));
                }
            }
        }
        "mise.lock" => {
            let tools = doc.get("tools").and_then(toml::Value::as_table);
            for tool in TOOLS {
                let entries = tools
                    .and_then(|tools| tools.get(tool.name()))
                    .and_then(toml::Value::as_array)
                    .into_iter()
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
