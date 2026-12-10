// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{MBX_KEY, RUST_KEYS};

use super::actions::{ActionStep, action_input};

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
    Site {
        tool,
        form,
        line,
        value: value.trim_start_matches('v').to_owned(),
    }
}

pub(super) fn token(text: &str) -> &str {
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

pub(super) fn boundary(before: Option<char>, excluded: &[char]) -> bool {
    before.is_none_or(|c| !(c.is_ascii_alphanumeric() || excluded.contains(&c)))
}

pub(super) fn channel(text: &str) -> Option<String> {
    let text = text.trim_start_matches([' ', '\'', '"']);
    if text.starts_with('$') {
        return Some("<expression>".to_owned());
    }
    let value = token(text);
    (!value.is_empty()).then(|| value.to_owned())
}

fn toolchain_env(line_no: usize, line: &str, out: &mut Vec<Site>) {
    let Some(at) = line.find("RUSTUP_TOOLCHAIN") else {
        return;
    };
    let rest = line[at + "RUSTUP_TOOLCHAIN".len()..].trim_start();
    let Some(rest) = rest.strip_prefix(':').or_else(|| rest.strip_prefix('=')) else {
        return;
    };
    if let Some(value) = channel(rest.trim_start()) {
        out.push(site(Tool::Rust, "RUSTUP_TOOLCHAIN", line_no, &value));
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

const VALUE_FLAGS: [&str; 5] = ["--profile", "-c", "--component", "-t", "--target"];

fn first_channel(words: &str) -> Option<&str> {
    let mut words = words.split_whitespace();
    while let Some(word) = words.next() {
        if VALUE_FLAGS.contains(&word) {
            words.next();
        } else if !word.starts_with('-') {
            return Some(word);
        }
    }
    None
}

fn toolchain_install(line_no: usize, line: &str, out: &mut Vec<Site>) {
    for (marker, form) in [
        ("rustup toolchain install ", "rustup toolchain install"),
        ("rustup default ", "rustup default"),
        ("rustup update ", "rustup update"),
    ] {
        for (start, _) in line.match_indices(marker) {
            let words = line[start + marker.len()..].trim_start_matches(['\'', '"']);
            if let Some(value) = first_channel(words).and_then(channel) {
                out.push(site(Tool::Rust, form, line_no, &value));
            }
        }
    }
}

fn image_tags(line_no: usize, line: &str, out: &mut Vec<Site>) {
    for (start, _) in line.match_indices("rust:") {
        if !boundary(line[..start].chars().next_back(), &['_', '-', '.']) {
            continue;
        }
        let version = token(&line[start + "rust:".len()..]);
        if versionish(version) {
            out.push(site(Tool::Rust, "image tag", line_no, version));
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
            release_urls(line_no, line, &mut out);
        }
        toolchain_action(line_no, line, &mut out);
        action_input(&mut action, line_no, line, &mut out);
    }
    out
}
