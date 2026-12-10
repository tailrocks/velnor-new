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

fn toolchain_env(line_no: usize, line: &str, out: &mut Vec<Site>) {
    let Some(at) = line.find("RUSTUP_TOOLCHAIN") else {
        return;
    };
    let rest = &line[at + "RUSTUP_TOOLCHAIN".len()..];
    let Some(rest) = rest.strip_prefix(':').or_else(|| rest.strip_prefix('=')) else {
        return;
    };
    let value = token(rest.trim_start_matches([' ', '\'', '"']));
    if !value.is_empty() {
        out.push(site(Tool::Rust, "RUSTUP_TOOLCHAIN", line_no, value));
    }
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
            if let Some(bare) = segment.strip_prefix('"') {
                out.push(site(tool, "VELNOR_MISE version", line_no, token(bare)));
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

const MBX_ACTION: &str = "jdx/mr-boxington-action@";

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

#[derive(Clone, Copy)]
struct ActionStep {
    key_column: usize,
    in_with: bool,
}

fn action_input(step: &mut Option<ActionStep>, line_no: usize, line: &str, out: &mut Vec<Site>) {
    let trimmed = line.trim_start();
    if trimmed.is_empty() {
        return;
    }
    let column = indent(line);
    if step.is_some_and(|open| column < open.key_column) {
        *step = None;
    }
    let (key_column, entry) = match trimmed.strip_prefix("- ") {
        Some(rest) => (column + 2, rest.trim_start()),
        None => (column, trimmed),
    };
    if entry
        .strip_prefix("uses:")
        .is_some_and(|value| value.trim_start().starts_with(MBX_ACTION))
    {
        *step = Some(ActionStep {
            key_column,
            in_with: false,
        });
        return;
    }
    let Some(open) = step.as_mut() else {
        return;
    };
    if column == open.key_column {
        open.in_with = entry.starts_with("with:");
        return;
    }
    if !open.in_with {
        return;
    }
    for (key, tool, form) in [
        ("toolchain:", Tool::Rust, "mbx action toolchain"),
        ("version:", Tool::Mbx, "mbx action version"),
    ] {
        if let Some(value) = trimmed.strip_prefix(key) {
            let value = token(value.trim_start_matches([' ', '\'', '"']));
            out.push(site(tool, form, line_no, value));
        }
    }
}

fn is_semver(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

fn compiler_identity(line_no: usize, line: &str, out: &mut Vec<Site>) {
    for program in ["rustc ", "cargo "] {
        for (start, _) in line.match_indices(program) {
            if !boundary(
                line[..start].chars().next_back(),
                &['_', '-', '/', '.', ':'],
            ) {
                continue;
            }
            let version = token(&line[start + program.len()..]);
            if is_semver(version) {
                out.push(site(Tool::Rust, "compiler identity", line_no, version));
            }
        }
    }
    for (start, _) in line.match_indices("release") {
        let rest = line[start + "release".len()..].trim_start_matches(['"', '\'', ')', ' ']);
        let Some(rest) = ["==", "!=", ":"]
            .iter()
            .find_map(|comparison| rest.strip_prefix(comparison))
        else {
            continue;
        };
        let version = token(rest.trim_start_matches([' ', '"', '\'']));
        if is_semver(version) {
            out.push(site(Tool::Rust, "compiler identity", line_no, version));
        }
    }
}

fn mbx_constant(line_no: usize, line: &str, out: &mut Vec<Site>) {
    const MARKER: &str = "MBX_VERSION = \"";
    for (start, _) in line.match_indices(MARKER) {
        let version = token(&line[start + MARKER.len()..]);
        if is_semver(version) {
            out.push(site(Tool::Mbx, "mbx version constant", line_no, version));
        }
    }
}

fn is_code(path: &str) -> bool {
    std::path::Path::new(path).extension().is_some_and(|ext| {
        ["sh", "py", "yml", "yaml", "toml"]
            .iter()
            .any(|code| ext.eq_ignore_ascii_case(code))
    })
}

pub(super) fn text_sites(path: &str, text: &str) -> Vec<Site> {
    let code = is_code(path);
    let mut out = Vec::new();
    let mut action: Option<ActionStep> = None;
    for (index, line) in text.lines().enumerate() {
        let line_no = index + 1;
        toolchain_env(line_no, line, &mut out);
        mise_env(line_no, line, &mut out);
        exec_pins(line_no, line, &mut out);
        toolchain_install(line_no, line, &mut out);
        image_tags(line_no, line, &mut out);
        if code {
            compiler_identity(line_no, line, &mut out);
            mbx_constant(line_no, line, &mut out);
        }
        action_input(&mut action, line_no, line, &mut out);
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
