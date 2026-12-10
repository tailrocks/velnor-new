// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{MBX_KEY, RUST_KEYS};

use super::actions::{ActionStep, action_input};
use super::toolchain_forms::{docker_args, image_tags, rustup_sites, toolchain_env};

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

    pub(super) fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Rust => RUST_KEYS,
            Self::Mbx => &[MBX_KEY],
        }
    }
}

pub(super) const TOOLS: [Tool; 2] = [Tool::Rust, Tool::Mbx];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Site {
    pub(super) tool: Tool,
    pub(super) form: &'static str,
    pub(super) line: usize,
    pub(super) value: String,
}

pub(super) fn site(tool: Tool, form: &'static str, line: usize, value: &str) -> Site {
    let value = match tool {
        Tool::Rust => value,
        Tool::Mbx => value.trim_start_matches('v'),
    };
    Site {
        tool,
        form,
        line,
        value: value.to_owned(),
    }
}

pub(super) fn token(text: &str) -> &str {
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '_')))
        .unwrap_or(text.len());
    &text[..end]
}

pub(super) fn versionish(token: &str) -> bool {
    token
        .trim_start_matches('v')
        .starts_with(|c: char| c.is_ascii_digit())
        || matches!(token, "stable" | "latest" | "nightly" | "beta")
}

pub(super) fn boundary(before: Option<char>, excluded: &[char]) -> bool {
    before.is_none_or(|c| !(c.is_ascii_alphanumeric() || excluded.contains(&c)))
}

pub(super) const EXPRESSION: &str = "<expression>";

pub(super) fn channel(text: &str) -> Option<String> {
    let text = text.trim_start_matches([' ', '\'', '"']);
    if text.starts_with('$') {
        return Some(EXPRESSION.to_owned());
    }
    let value = token(text);
    (!value.is_empty()).then(|| value.to_owned())
}

fn mise_env(line_no: usize, line: &str, out: &mut Vec<Site>) {
    if !line.contains("VELNOR_MISE_") {
        return;
    }
    let keys: Vec<(Tool, String)> = TOOLS
        .into_iter()
        .flat_map(|tool| {
            tool.keys()
                .iter()
                .map(move |key| (tool, format!("\"{key}\" = ")))
        })
        .collect();
    for (tool, key) in &keys {
        for (start, _) in line.match_indices(key.as_str()) {
            let mut segment = &line[start + key.len()..];
            for (_, other) in &keys {
                segment = segment.split(other.as_str()).next().unwrap_or(segment);
            }
            if let Some(bare) = segment.strip_prefix('"') {
                out.push(site(*tool, "VELNOR_MISE version", line_no, token(bare)));
            }
            for (marker, form) in [
                ("version = \"", "VELNOR_MISE version"),
                ("specifiers = [\"", "VELNOR_MISE specifiers"),
            ] {
                if let Some((_, after)) = segment.split_once(marker) {
                    out.push(site(*tool, form, line_no, token(after)));
                }
            }
        }
    }
}

fn exec_pins(line_no: usize, line: &str, strict: bool, out: &mut Vec<Site>) {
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
            let Some(version) = after.strip_prefix('@') else {
                continue;
            };
            let version = version.trim_start_matches(['\'', '"']);
            let value = if version.starts_with('$') {
                EXPRESSION
            } else {
                token(version)
            };
            if !value.is_empty() && (strict || versionish(value)) {
                out.push(site(tool, "exec pin", line_no, value));
            }
        }
    }
}

pub(super) fn is_semver(text: &str) -> bool {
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

fn release_urls(line_no: usize, line: &str, out: &mut Vec<Site>) {
    const MARKER: &str = "mr-boxington/releases/download/v";
    for (start, _) in line.match_indices(MARKER) {
        let version = token(&line[start + MARKER.len()..]);
        if is_semver(version) {
            out.push(site(Tool::Mbx, "mbx release url", line_no, version));
        }
    }
}

fn toolchain_action(line_no: usize, line: &str, out: &mut Vec<Site>) {
    const MARKER: &str = "rust-toolchain@";
    if !line.contains("uses:") {
        return;
    }
    for (start, _) in line.match_indices(MARKER) {
        let reference = token(&line[start + MARKER.len()..]);
        out.push(site(
            Tool::Rust,
            "rust-toolchain action",
            line_no,
            reference,
        ));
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
        ["sh", "py", "yml", "yaml", "toml", "lock"]
            .iter()
            .any(|code| ext.eq_ignore_ascii_case(code))
    })
}

fn is_dockerfile(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.starts_with("Dockerfile") || name.ends_with(".Dockerfile")
}

pub(super) fn text_sites(path: &str, text: &str) -> Vec<Site> {
    let code = is_code(path);
    let strict = code || is_dockerfile(path);
    let lines: Vec<&str> = text.lines().collect();
    let args = docker_args(&lines);
    let mut out = Vec::new();
    let mut action: Option<ActionStep> = None;
    for (index, line) in lines.iter().enumerate() {
        let line_no = index + 1;
        toolchain_env(line_no, &lines, strict, &mut out);
        mise_env(line_no, line, &mut out);
        exec_pins(line_no, line, strict, &mut out);
        rustup_sites(line_no, line, strict, &mut out);
        image_tags(line_no, line, strict, &args, &mut out);
        if code {
            compiler_identity(line_no, line, &mut out);
            mbx_constant(line_no, line, &mut out);
            release_urls(line_no, line, &mut out);
        }
        toolchain_action(line_no, line, &mut out);
        action_input(&mut action, line_no, line, &mut out);
    }
    out
}
