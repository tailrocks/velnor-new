// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use velnor_release::{MBX_KEY, RUST_KEYS};

use super::actions::{ActionStep, action_input};
use super::env_forms::{image_tags, toolchain_env};
use super::mise_forms::mise_env;
use super::toolchain_forms::{flag_sites, plus_sites, rustup_sites};

pub(super) const NO_AT: usize = usize::MAX;
pub(super) const UNCLASSIFIED: &str = "<unclassified>";
pub(super) const UNREADABLE: &str = "<unreadable>";
pub(super) const UNCLASSIFIED_FORM: &str = "unclassified mention";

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
    pub(super) at: usize,
}

impl Site {
    pub(super) fn at(mut self, at: usize) -> Self {
        self.at = at;
        self
    }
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
        at: NO_AT,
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

pub(super) fn expression(text: &str) -> String {
    let end = if text.starts_with("${{") {
        text.find("}}").map(|end| end + 2)
    } else if text.starts_with("${") {
        text.find('}').map(|end| end + 1)
    } else if text.starts_with("$(") {
        text.find(')').map(|end| end + 1)
    } else {
        let name = text[1..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(text.len() - 1);
        Some(name + 1)
    };
    text[..end.unwrap_or(text.len())].to_owned()
}

pub(super) fn channel(text: &str) -> Option<String> {
    let text = text.trim_start_matches([' ', '\'', '"']);
    if text.starts_with('$') {
        return Some(expression(text));
    }
    let value = token(text);
    (!value.is_empty()).then(|| value.to_owned())
}

pub(super) struct Logical {
    pub(super) number: usize,
    pub(super) text: String,
}

pub(super) fn logical(text: &str) -> Vec<Logical> {
    let physical: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut index = 0;
    while index < physical.len() {
        let number = index + 1;
        let mut current = physical[index].to_owned();
        while current.ends_with('\\') && index + 1 < physical.len() {
            current.pop();
            current.push(' ');
            current.push_str(physical[index + 1].trim_start());
            index += 1;
        }
        out.push(Logical {
            number,
            text: current,
        });
        index += 1;
    }
    out
}

pub(super) struct Exec<'a> {
    pub(super) tool: Tool,
    pub(super) at: usize,
    pub(super) version: &'a str,
}

pub(super) fn exec_starts(line: &str) -> Vec<Exec<'_>> {
    let mut out = Vec::new();
    for tool in TOOLS {
        for (start, _) in line.match_indices(tool.name()) {
            let anchor = if tool == Tool::Rust && line[..start].ends_with("core:") {
                start - "core:".len()
            } else {
                start
            };
            if !boundary(
                line[..anchor].chars().next_back(),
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
            out.push(Exec {
                tool,
                at: anchor,
                version: version.trim_start_matches(['\'', '"']),
            });
        }
    }
    out
}

fn exec_pins(line_no: usize, line: &str, strict: bool, out: &mut Vec<Site>) {
    for exec in exec_starts(line) {
        let value = if exec.version.starts_with('$') {
            expression(exec.version)
        } else {
            token(exec.version).to_owned()
        };
        if !value.is_empty() && (strict || versionish(&value)) {
            out.push(site(exec.tool, "exec pin", line_no, &value).at(exec.at));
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
            out.push(site(Tool::Mbx, "mbx release url", line_no, version).at(start));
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
        out.push(site(Tool::Rust, "rust-toolchain action", line_no, reference).at(start));
    }
}

fn mbx_constant(line_no: usize, line: &str, out: &mut Vec<Site>) {
    const MARKER: &str = "MBX_VERSION = \"";
    for (start, _) in line.match_indices(MARKER) {
        let version = token(&line[start + MARKER.len()..]);
        if is_semver(version) {
            out.push(site(Tool::Mbx, "mbx version constant", line_no, version).at(start));
        }
    }
}

const LENIENT_EXTENSIONS: [&str; 5] = ["md", "txt", "rst", "adoc", "rs"];
pub(super) const RECORDED_TREES: [&str; 3] = [
    "docs/",
    "crates/velnor-ci/tests/it/data/",
    "crates/velnor-gen/tests/it/trust_snapshots/",
];

pub(super) fn lenient(path: &str) -> bool {
    RECORDED_TREES.iter().any(|tree| path.starts_with(tree))
        || Path::new(path).extension().is_some_and(|extension| {
            LENIENT_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

pub(super) fn text_sites(path: &str, text: &str) -> Vec<Site> {
    let strict = !lenient(path);
    let lines = logical(text);
    let mut out = Vec::new();
    let mut action: Option<ActionStep> = None;
    for (index, entry) in lines.iter().enumerate() {
        let (number, line) = (entry.number, entry.text.as_str());
        toolchain_env(index, &lines, strict, &mut out);
        mise_env(number, line, &mut out);
        exec_pins(number, line, strict, &mut out);
        rustup_sites(number, line, strict, &mut out);
        image_tags(index, &lines, strict, &mut out);
        if strict {
            flag_sites(number, line, &mut out);
            plus_sites(number, line, &mut out);
            compiler_identity(number, line, &mut out);
            mbx_constant(number, line, &mut out);
            release_urls(number, line, &mut out);
        }
        toolchain_action(number, line, &mut out);
        action_input(&mut action, number, line, &mut out);
    }
    out
}
