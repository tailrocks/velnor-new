// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use super::env_forms::{env_benign, env_starts, image_starts};
use super::forms::{
    Logical, NO_AT, Site, Tool, UNCLASSIFIED, UNCLASSIFIED_FORM, boundary, exec_starts, logical,
    site, text_sites,
};
use super::toml_forms::is_structural;
use super::toolchain_forms::{
    flag_starts, flag_value, plus_starts, rustup_args, rustup_benign, rustup_starts,
};

const CHANNELS: [&str; 3] = ["nightly", "stable", "beta"];

fn input_starts(line: &str) -> Vec<usize> {
    line.match_indices("toolchain:")
        .map(|(start, _)| start)
        .filter(|start| {
            let after = &line[start + "toolchain:".len()..];
            boundary(line[..*start].chars().next_back(), &['_', '-', '.'])
                && !after.starts_with(':')
                && !after.trim_start().starts_with('{')
        })
        .collect()
}

fn channel_plus_starts(line: &str) -> Vec<usize> {
    line.match_indices('+')
        .map(|(start, _)| start)
        .filter(|start| {
            let before = line[..*start].chars().next_back();
            let opens = before.is_none_or(|c| c.is_whitespace() || "'\"([,".contains(c));
            let tail = &line[start + 1..];
            let word = tail
                .find(|c: char| !c.is_ascii_alphabetic())
                .map_or(tail, |end| &tail[..end]);
            opens
                && CHANNELS.contains(&word)
                && !tail[word.len()..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric())
        })
        .collect()
}

fn mbx_version_starts(line: &str) -> Vec<usize> {
    const MARKER: &str = "MBX_VERSION = \"";
    line.match_indices(MARKER)
        .map(|(start, _)| start)
        .filter(|start| {
            let rest = &line[start + MARKER.len()..];
            rest.strip_prefix('v')
                .unwrap_or(rest)
                .starts_with(|c: char| c.is_ascii_digit())
        })
        .collect()
}

fn keyed_starts(line: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for (start, _) in line.match_indices("core:rust") {
        let before = &line[..start];
        if !(before.ends_with("backend = \"") || before.ends_with("backend = '")) {
            out.push(start);
        }
    }
    for (start, _) in line.match_indices("mr-boxington") {
        let rest = &line[start + "mr-boxington".len()..];
        let rest = rest.strip_prefix(['\'', '"']).unwrap_or(rest);
        if rest.trim_start().starts_with('=')
            && boundary(line[..start].chars().next_back(), &['_', '-', '/', '.'])
        {
            out.push(start);
        }
    }
    out
}

fn occurrences(line: &str, structural: bool) -> BTreeSet<usize> {
    let mut at = BTreeSet::new();
    for start in rustup_starts(line) {
        if !rustup_benign(&rustup_args(line, start)) {
            at.insert(start);
        }
    }
    for start in env_starts(line) {
        if !env_benign(line, start) {
            at.insert(start);
        }
    }
    at.extend(plus_starts(line));
    at.extend(channel_plus_starts(line));
    for (start, flag) in flag_starts(line) {
        if flag_value(line, start, flag).as_deref() != Some("none") {
            at.insert(start);
        }
    }
    at.extend(input_starts(line));
    at.extend(
        line.match_indices("rust-toolchain@")
            .map(|(start, _)| start),
    );
    at.extend(exec_starts(line).iter().map(|exec| exec.at));
    at.extend(image_starts(line));
    at.extend(
        line.match_indices("mr-boxington/releases/download/")
            .map(|(start, _)| start),
    );
    at.extend(mbx_version_starts(line));
    if !structural {
        at.extend(keyed_starts(line));
    }
    at
}

pub(super) fn unclassified(lines: &[Logical], sites: &[Site], structural: bool) -> Vec<Site> {
    let mut out = Vec::new();
    for line in lines {
        let claimed: BTreeSet<usize> = sites
            .iter()
            .filter(|found| found.line == line.number && found.at != NO_AT)
            .map(|found| found.at)
            .collect();
        for at in occurrences(&line.text, structural) {
            if !claimed.contains(&at) {
                out.push(site(Tool::Rust, UNCLASSIFIED_FORM, line.number, UNCLASSIFIED).at(at));
            }
        }
    }
    out
}

pub(super) fn all_sites(path: &str, text: &str) -> Vec<Site> {
    let mut sites = text_sites(path, text);
    let found = unclassified(&logical(text), &sites, is_structural(path));
    sites.extend(found);
    sites
}
