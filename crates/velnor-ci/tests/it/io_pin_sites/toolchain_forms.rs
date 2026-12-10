// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use super::forms::{EXPRESSION, Site, Tool, boundary, channel, site, token, versionish};

const UNREADABLE: &str = "<unreadable>";
const FLOATING: &str = "<none>";
const VALUE_FLAGS: [&str; 7] = [
    "--profile",
    "-c",
    "--component",
    "-t",
    "--target",
    "--default-host",
    "--path",
];

struct Command {
    names: &'static [&'static str],
    form: &'static str,
    first_only: bool,
    prose_too: bool,
}

const COMMANDS: [Command; 6] = [
    Command {
        names: &["toolchain", "install"],
        form: "rustup toolchain install",
        first_only: false,
        prose_too: true,
    },
    Command {
        names: &["install"],
        form: "rustup toolchain install",
        first_only: false,
        prose_too: false,
    },
    Command {
        names: &["update"],
        form: "rustup update",
        first_only: false,
        prose_too: true,
    },
    Command {
        names: &["default"],
        form: "rustup default",
        first_only: true,
        prose_too: true,
    },
    Command {
        names: &["override", "set"],
        form: "rustup override",
        first_only: true,
        prose_too: false,
    },
    Command {
        names: &["run"],
        form: "rustup run",
        first_only: true,
        prose_too: false,
    },
];

fn words(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let quotes = rest.len() - rest.trim_start_matches(['\'', '"']).len();
        let skip = if rest[quotes..].starts_with("${{") {
            rest.find("}}").map_or(0, |at| at + 2)
        } else {
            0
        };
        let end = rest[skip..]
            .find(char::is_whitespace)
            .map_or(rest.len(), |at| skip + at);
        found.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    found
}

struct Word<'a> {
    bare: &'a str,
    closes: bool,
}

fn word(raw: &str) -> Word<'_> {
    let bare = raw.trim_start_matches(['\'', '"']);
    let closes = bare.len() == raw.len() && raw.ends_with(['\'', '"']);
    Word {
        bare: bare.trim_end_matches(['\'', '"']),
        closes,
    }
}

fn positionals(words: &[&str], (first_only, strict): (bool, bool)) -> Vec<String> {
    let mut found = Vec::new();
    let mut words = words.iter();
    while let Some(raw) = words.next() {
        let Word { bare, closes } = word(raw);
        if bare.starts_with(['&', '|', ';', '<', '>', ')', '#', '\\']) {
            break;
        }
        if VALUE_FLAGS.contains(&bare) {
            words.next();
        } else if !bare.starts_with('-') {
            match channel(bare) {
                Some(value) => found.push(value),
                None if strict => found.push(UNREADABLE.to_owned()),
                None => {}
            }
            if first_only {
                break;
            }
        }
        if closes {
            break;
        }
    }
    found
}

fn flag_values(
    line_no: usize,
    line: &str,
    (flag, form): (&str, &'static str),
    out: &mut Vec<Site>,
) {
    for (start, _) in line.match_indices(flag) {
        if !boundary(line[..start].chars().next_back(), &['-', '_']) {
            continue;
        }
        let after = &line[start + flag.len()..];
        let value = match after.strip_prefix('=') {
            Some(value) => value,
            None if after.starts_with(char::is_whitespace) => after.trim_start(),
            None => continue,
        };
        let value = channel(value).unwrap_or_else(|| UNREADABLE.to_owned());
        if value != "none" {
            out.push(site(Tool::Rust, form, line_no, &value));
        }
    }
}

fn plus_toolchains(line_no: usize, line: &str, out: &mut Vec<Site>) {
    for program in ["cargo", "rustc", "rustfmt", "rustdoc"] {
        for (start, _) in line.match_indices(program) {
            if !boundary(line[..start].chars().next_back(), &['_', '-', '.', '/']) {
                continue;
            }
            let after = &line[start + program.len()..];
            let Some(value) = after
                .starts_with(' ')
                .then(|| after.trim_start().strip_prefix('+'))
                .flatten()
                .filter(|value| value.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '$'))
            else {
                continue;
            };
            let value = channel(value).unwrap_or_else(|| UNREADABLE.to_owned());
            out.push(site(Tool::Rust, "cargo toolchain", line_no, &value));
        }
    }
}

pub(super) fn rustup_sites(line_no: usize, line: &str, strict: bool, out: &mut Vec<Site>) {
    for (start, _) in line.match_indices("rustup") {
        let end = start + "rustup".len();
        let after = &line[end..];
        if !boundary(line[..start].chars().next_back(), &['_', '-', '.'])
            || !after
                .chars()
                .next()
                .is_none_or(|next| next.is_whitespace() || matches!(next, '\'' | '"'))
        {
            continue;
        }
        let tail = words(after);
        let args: Vec<&str> = tail
            .iter()
            .copied()
            .skip_while(|raw| word(raw).bare.starts_with('-'))
            .collect();
        for command in COMMANDS {
            let names = command.names;
            let matches = (strict || command.prose_too)
                && args.len() >= names.len()
                && args
                    .iter()
                    .zip(names)
                    .all(|(raw, name)| word(raw).bare == *name);
            if !matches {
                continue;
            }
            let first_only = command.first_only || !strict;
            let mut channels = positionals(&args[names.len()..], (first_only, strict));
            if channels.is_empty() && strict && command.form == "rustup update" {
                channels.push(FLOATING.to_owned());
            }
            for value in channels {
                out.push(site(Tool::Rust, command.form, line_no, &value));
            }
        }
    }
    if strict {
        if line.contains("rustup") {
            flag_values(line_no, line, ("--toolchain", "rustup toolchain flag"), out);
        }
        flag_values(
            line_no,
            line,
            ("--default-toolchain", "default toolchain flag"),
            out,
        );
        plus_toolchains(line_no, line, out);
    }
}

pub(super) fn toolchain_env(line_no: usize, lines: &[&str], strict: bool, out: &mut Vec<Site>) {
    let line = lines[line_no - 1];
    for (start, _) in line.match_indices("RUSTUP_TOOLCHAIN") {
        if !boundary(line[..start].chars().next_back(), &['_', '$', '{']) {
            continue;
        }
        let after = line[start + "RUSTUP_TOOLCHAIN".len()..]
            .trim_start_matches(['\'', '"', ']', ' ', '\t']);
        let (colon, value) = match (after.strip_prefix(':'), after.strip_prefix('=')) {
            (Some(value), _) => (true, value.trim_start()),
            (None, Some(value)) => (false, value.trim_start()),
            (None, None) => continue,
        };
        let found = if strict && colon && (value.is_empty() || value.starts_with(['|', '>'])) {
            let indent = line.len() - line.trim_start().len();
            let next = lines[line_no..].iter().find(|next| !next.trim().is_empty());
            Some(
                next.filter(|next| next.len() - next.trim_start().len() > indent)
                    .and_then(|next| channel(next.trim()))
                    .unwrap_or_else(|| UNREADABLE.to_owned()),
            )
        } else {
            channel(value)
        };
        if let Some(value) = found {
            out.push(site(Tool::Rust, "RUSTUP_TOOLCHAIN", line_no, &value));
        }
    }
}

pub(super) fn docker_args(lines: &[&str]) -> BTreeMap<String, String> {
    lines
        .iter()
        .filter_map(|line| line.trim_start().strip_prefix("ARG "))
        .filter_map(|rest| rest.trim().split_once('='))
        .map(|(name, value)| {
            (
                name.trim().to_owned(),
                channel(value).unwrap_or_else(|| EXPRESSION.to_owned()),
            )
        })
        .collect()
}

pub(super) fn image_tags(
    line_no: usize,
    line: &str,
    strict: bool,
    args: &BTreeMap<String, String>,
    out: &mut Vec<Site>,
) {
    for (start, _) in line.match_indices("rust:") {
        if !boundary(line[..start].chars().next_back(), &['_', '-', '.']) {
            continue;
        }
        let tag = &line[start + "rust:".len()..];
        let value = match tag.strip_prefix("${").or_else(|| tag.strip_prefix('$')) {
            Some(reference) => {
                let name: String = reference
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                args.get(&name)
                    .cloned()
                    .unwrap_or_else(|| EXPRESSION.to_owned())
            }
            None => token(tag).to_owned(),
        };
        if !value.is_empty() && (strict || versionish(&value)) {
            out.push(site(Tool::Rust, "image tag", line_no, &value));
        }
    }
}
