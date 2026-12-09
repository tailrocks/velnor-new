// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/io");
const AUDIT: &str = "audit/dep_info";
const READER: &str = "audit/dep_info/foreign/evidence.rs";

const FILE_ACCESS: [&str; 9] = [
    "fs::",
    "File::",
    "OpenOptions",
    ".metadata(",
    ".exists()",
    ".is_file()",
    ".is_dir()",
    ".is_symlink()",
    ".modified()",
];
const FILE_CALLS: [&str; 3] = ["read", "modified", "canonicalize"];
const NESTED_UNITS: [&str; 2] = ["ForeignTargetDepInfo", "ForeignBuildOutput"];
const CONSUMERS: [&str; 5] = [
    "units.rs",
    "units/foreign.rs",
    "units/built.rs",
    "units/workspace.rs",
    "audit/record.rs",
];
const UNREAD: [&str; 2] = ["invoked.timestamp", ".fingerprint"];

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

fn relative(path: &Path) -> String {
    path.strip_prefix(SOURCE)
        .unwrap_or_else(|error| unreachable!("{error}"))
        .display()
        .to_string()
}

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| unreachable!("{error}"))
}

fn calls(text: &str, name: &str) -> bool {
    let pattern = format!("{name}(");
    text.match_indices(&pattern).any(|(at, _)| {
        !text[..at]
            .chars()
            .next_back()
            .is_some_and(|before| before.is_alphanumeric() || before == '_')
    })
}

fn all() -> Vec<PathBuf> {
    let mut found = Vec::new();
    sources(Path::new(SOURCE), &mut found);
    found.sort();
    found
}

#[test]
fn only_the_evidence_reader_touches_a_nested_target_file() {
    let files: Vec<PathBuf> = all()
        .into_iter()
        .filter(|path| relative(path).starts_with(AUDIT))
        .filter(|path| relative(path).contains("foreign"))
        .collect();
    assert!(files.len() >= 3, "{files:?}");
    let mut readers = 0;
    for file in &files {
        let source = text(file);
        let touches = FILE_ACCESS.iter().any(|token| source.contains(token))
            || FILE_CALLS.iter().any(|name| calls(&source, name));
        if relative(file) == READER {
            readers += 1;
            assert!(touches, "the reader reads nothing");
        } else {
            assert!(
                !touches,
                "{} reads nested target files outside {READER}",
                relative(file)
            );
        }
    }
    assert_eq!(readers, 1);
}

#[test]
fn nested_target_units_reach_only_the_recorder() {
    for file in all() {
        let source = text(&file);
        let name = relative(&file);
        if NESTED_UNITS.iter().any(|unit| source.contains(unit)) {
            assert!(
                CONSUMERS.contains(&name.as_str()) || name.contains("tests"),
                "{name} consumes nested target units"
            );
        }
    }
}

#[test]
fn nested_fingerprints_and_timestamps_are_never_read_for_trust() {
    for file in all() {
        let name = relative(&file);
        if name.starts_with(AUDIT) && name.contains("foreign") || name == "units/foreign.rs" {
            let source = text(&file);
            for token in UNREAD {
                assert!(!source.contains(token), "{name} reads {token}");
            }
        }
    }
}
