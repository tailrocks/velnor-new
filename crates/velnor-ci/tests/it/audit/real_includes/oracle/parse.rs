// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

const RERUN_PREFIXES: [&str; 2] = ["cargo:rerun-if-changed=", "cargo::rerun-if-changed="];

pub(super) fn dep_info_files(text: &str) -> Vec<String> {
    text.replace("\\\n", " ")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .flat_map(|line| after_the_target(line).map_or_default(names))
        .collect()
}

pub(super) fn rerun_files(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            RERUN_PREFIXES
                .iter()
                .find_map(|prefix| line.strip_prefix(prefix))
        })
        .map(str::to_owned)
        .collect()
}

fn after_the_target(line: &str) -> Option<&str> {
    let bytes = line.as_bytes();
    (0..bytes.len().saturating_sub(1))
        .find(|&at| {
            bytes[at] == b':' && bytes[at + 1] == b' ' && (at == 0 || bytes[at - 1] != b'\\')
        })
        .map(|at| &line[at + 2..])
}

fn names(dependencies: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut current = String::new();
    let mut chars = dependencies.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&' ') => {
                current.push(' ');
                chars.next();
            }
            ' ' => found.extend((!current.is_empty()).then(|| std::mem::take(&mut current))),
            _ => current.push(c),
        }
    }
    found.extend((!current.is_empty()).then_some(current));
    found
}
