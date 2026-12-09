// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
const HOME: &str = "io/units/nested.rs";
const METHODS: [&str; 2] = ["contains", "label"];
const FILE_ACCESS: [&str; 15] = [
    "fs::",
    "File",
    "OpenOptions",
    "metadata",
    "read_dir",
    "canonicalize",
    "read_link",
    "read_to_string",
    ".exists()",
    ".is_file()",
    ".is_dir()",
    ".is_symlink()",
    ".modified()",
    "std::fs",
    "tokio::fs",
];
const ALIASES: [&str; 3] = ["fs as ", "{fs as", ", fs as"];
const GONE: [&str; 6] = [
    "ForeignTargetDepInfo",
    "ForeignBuildOutput",
    "record_foreign_dep_info",
    "record_foreign_build_output",
    "require_build_outputs",
    "fn build_package",
];

fn sources(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).unwrap_or_else(|error| unreachable!("{error}")) {
        let path = entry.unwrap_or_else(|error| unreachable!("{error}")).path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

fn all() -> Vec<(String, String)> {
    let mut found = Vec::new();
    sources(Path::new(SOURCE), &mut found);
    found.sort();
    found
        .into_iter()
        .map(|path| {
            let name = path
                .strip_prefix(SOURCE)
                .unwrap_or_else(|error| unreachable!("{error}"))
                .display()
                .to_string();
            let text = fs::read_to_string(&path).unwrap_or_else(|error| unreachable!("{error}"));
            (name, text)
        })
        .collect()
}

fn closing(text: &str, open: usize, left: char, right: char) -> usize {
    let mut depth = 0usize;
    for (at, character) in text[open..].char_indices() {
        if character == left {
            depth += 1;
        } else if character == right && depth > 0 {
            depth -= 1;
            if depth == 0 {
                return open + at;
            }
        }
    }
    text.len() - 1
}

fn functions(text: &str) -> Vec<(&str, &str)> {
    let mut found = Vec::new();
    for (at, _) in text.match_indices("fn ") {
        let before = text[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let Some(open) = text[at..].find('(').map(|offset| at + offset) else {
            continue;
        };
        let close = closing(text, open, '(', ')');
        let Some(body) = text[close..].find(['{', ';']).map(|offset| close + offset) else {
            continue;
        };
        if text[body..].starts_with(';') {
            continue;
        }
        found.push((
            &text[open..=close],
            &text[body..=closing(text, body, '{', '}')],
        ));
    }
    found
}

fn nested_methods(text: &str) -> Vec<String> {
    let start = text
        .find("impl NestedPath {")
        .unwrap_or_else(|| unreachable!("no inherent impl of NestedPath"));
    let block = &text[start..=closing(text, start + "impl NestedPath ".len(), '{', '}')];
    block
        .match_indices("fn ")
        .map(|(at, _)| {
            block[at + 3..]
                .split(['(', '<'])
                .next()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

#[test]
fn a_nested_path_has_the_exact_allowlisted_api() {
    let files = all();
    let (_, home) = files
        .iter()
        .find(|(name, _)| name == HOME)
        .unwrap_or_else(|| unreachable!("{HOME} does not exist"));
    assert!(
        home.contains("pub(in crate::io) struct NestedPath(PathBuf);"),
        "the field must stay private"
    );
    assert!(
        home.contains("#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]\npub(in crate::io) struct NestedPath"),
        "no derive may add an accessor"
    );
    assert_eq!(nested_methods(home), METHODS, "the method allowlist");
    for (name, text) in &files {
        assert!(
            !text.contains("for NestedPath"),
            "{name} implements a trait for NestedPath"
        );
        if name != HOME {
            assert!(
                !text.contains("NestedPath(") && !text.contains("NestedPath {"),
                "{name} constructs or opens a NestedPath"
            );
        }
    }
}

#[test]
fn no_function_taking_a_nested_path_touches_the_file_system() {
    let mut inspected = 0;
    for (name, text) in all() {
        if text.contains("NestedPath") {
            for alias in ALIASES {
                assert!(!text.contains(alias), "{name} aliases fs: `{alias}`");
            }
        }
        for (parameters, body) in functions(&text) {
            let own = text.contains("impl NestedPath {") && name == HOME && body.contains("self.0");
            if !parameters.contains("NestedPath") && !own {
                continue;
            }
            inspected += 1;
            for token in FILE_ACCESS {
                assert!(
                    !body.contains(token),
                    "{name}: a function taking a NestedPath uses `{token}`: {parameters}"
                );
            }
        }
    }
    assert!(inspected >= 1, "no function takes a NestedPath");
}

#[test]
fn the_nested_evidence_readers_are_gone() {
    for (name, text) in all() {
        for token in GONE {
            assert!(!text.contains(token), "{name} still has {token}");
        }
    }
    for file in ["audit/dep_info/foreign.rs", "io/units/foreign.rs"] {
        assert!(
            !Path::new(SOURCE).join(file).exists()
                && !Path::new(SOURCE).join("io").join(file).exists(),
            "{file} still exists"
        );
    }
}
