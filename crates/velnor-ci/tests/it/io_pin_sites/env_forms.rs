// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use super::forms::{Logical, Site, Tool, UNREADABLE, boundary, channel, site, token, versionish};

const ENV: &str = "RUSTUP_TOOLCHAIN";

pub(super) fn env_starts(line: &str) -> Vec<usize> {
    line.match_indices(ENV)
        .map(|(start, _)| start)
        .filter(|start| {
            boundary(line[..*start].chars().next_back(), &['_', '$', '{'])
                && !line[start + ENV.len()..]
                    .chars()
                    .next()
                    .is_some_and(|next| next.is_ascii_alphanumeric() || next == '_')
        })
        .collect()
}

pub(super) fn env_benign(line: &str, start: usize) -> bool {
    line[start + ENV.len()..]
        .trim_start_matches(['\'', '"'])
        .trim_start()
        .chars()
        .next()
        .is_none_or(|first| ",]){};".contains(first))
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

pub(super) fn toolchain_env(index: usize, lines: &[Logical], strict: bool, out: &mut Vec<Site>) {
    let line = lines[index].text.as_str();
    for start in env_starts(line) {
        let after = line[start + ENV.len()..].trim_start_matches(['\'', '"', ']', ' ', '\t']);
        let (colon, value) = match (after.strip_prefix(':'), after.strip_prefix('=')) {
            (Some(value), _) => (true, value.trim_start()),
            (None, Some(value)) => (false, value.trim_start()),
            (None, None) => continue,
        };
        let found = if strict && colon && (value.is_empty() || value.starts_with(['|', '>'])) {
            let next = lines[index + 1..]
                .iter()
                .map(|next| next.text.as_str())
                .find(|next| !next.trim().is_empty());
            Some(
                next.filter(|next| indent(next) > indent(line))
                    .and_then(|next| channel(next.trim()))
                    .unwrap_or_else(|| UNREADABLE.to_owned()),
            )
        } else if strict {
            Some(channel(value).unwrap_or_else(|| UNREADABLE.to_owned()))
        } else {
            channel(value)
        };
        if let Some(value) = found {
            out.push(site(Tool::Rust, "RUSTUP_TOOLCHAIN", lines[index].number, &value).at(start));
        }
    }
}

fn docker_args(lines: &[Logical], upto: usize) -> BTreeMap<String, String> {
    let mut args = BTreeMap::new();
    for line in &lines[..upto] {
        let text = line.text.trim_start();
        if text.starts_with("FROM ") {
            break;
        }
        let Some(rest) = text.strip_prefix("ARG ") else {
            continue;
        };
        if let Some((name, value)) = rest.trim().split_once('=') {
            args.insert(name.trim().to_owned(), channel(value).unwrap_or_default());
        }
    }
    args
}

pub(super) fn image_starts(line: &str) -> Vec<usize> {
    line.match_indices("rust:")
        .map(|(start, _)| start)
        .filter(|start| {
            boundary(line[..*start].chars().next_back(), &['_', '-', '.'])
                && !line[start + "rust:".len()..]
                    .chars()
                    .next()
                    .is_none_or(|next| next.is_whitespace() || next == ':')
        })
        .collect()
}

pub(super) fn image_tags(index: usize, lines: &[Logical], strict: bool, out: &mut Vec<Site>) {
    let line = lines[index].text.as_str();
    for start in image_starts(line) {
        let tag = &line[start + "rust:".len()..];
        let reference = tag.strip_prefix("${").or_else(|| tag.strip_prefix('$'));
        let value = match reference {
            Some(reference) => {
                let name: String = reference
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                match docker_args(lines, index).get(&name) {
                    Some(value) if !value.is_empty() => value.clone(),
                    _ => format!("${name}"),
                }
            }
            None => token(tag).to_owned(),
        };
        if !value.is_empty() && (strict || versionish(&value)) {
            out.push(site(Tool::Rust, "image tag", lines[index].number, &value).at(start));
        }
    }
}
