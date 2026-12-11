// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::forms::{Site, Tool, UNREADABLE, boundary, channel, site};

const FLOATING: &str = "<none>";
const BENIGN: [&str; 16] = [
    "component",
    "target",
    "show",
    "which",
    "self",
    "completions",
    "doctor",
    "man",
    "doc",
    "check",
    "help",
    "set",
    "--version",
    "-V",
    "--help",
    "-h",
];
const BENIGN_TOOLCHAIN: [&str; 5] = ["list", "uninstall", "remove", "link", "help"];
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

pub(super) fn flag_starts(line: &str) -> Vec<(usize, &'static str)> {
    let mut out = Vec::new();
    for flag in ["--toolchain", "--default-toolchain"] {
        for (start, _) in line.match_indices(flag) {
            if boundary(line[..start].chars().next_back(), &['-', '_']) {
                out.push((start, flag));
            }
        }
    }
    out
}

pub(super) fn flag_value(line: &str, start: usize, flag: &str) -> Option<String> {
    let after = &line[start + flag.len()..];
    let value = match after.strip_prefix('=') {
        Some(value) => value,
        None if after.starts_with(char::is_whitespace) => after.trim_start(),
        None => return None,
    };
    Some(channel(value).unwrap_or_else(|| UNREADABLE.to_owned()))
}

pub(super) fn flag_sites(line_no: usize, line: &str, out: &mut Vec<Site>) {
    for (start, flag) in flag_starts(line) {
        let Some(value) = flag_value(line, start, flag) else {
            continue;
        };
        if value == "none" {
            continue;
        }
        let form = if flag == "--toolchain" {
            "rustup toolchain flag"
        } else {
            "default toolchain flag"
        };
        out.push(site(Tool::Rust, form, line_no, &value).at(start));
    }
}

pub(super) fn plus_starts(line: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for program in ["cargo", "rustc", "rustfmt", "rustdoc"] {
        for (start, _) in line.match_indices(program) {
            if !boundary(line[..start].chars().next_back(), &['_', '-', '.']) {
                continue;
            }
            let after = &line[start + program.len()..];
            if !after.starts_with(char::is_whitespace) {
                continue;
            }
            let rest = after.trim_start().trim_start_matches(['\'', '"']);
            if rest.starts_with('+') {
                out.push(line.len() - rest.len());
            }
        }
    }
    out
}

pub(super) fn plus_sites(line_no: usize, line: &str, out: &mut Vec<Site>) {
    for at in plus_starts(line) {
        let value = line[at + 1..].trim_start_matches(['\'', '"']);
        if !value.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '$') {
            continue;
        }
        let value = channel(value).unwrap_or_else(|| UNREADABLE.to_owned());
        out.push(site(Tool::Rust, "cargo toolchain", line_no, &value).at(at));
    }
}

pub(super) fn rustup_starts(line: &str) -> Vec<usize> {
    line.match_indices("rustup")
        .map(|(start, _)| start)
        .filter(|start| {
            let before = line[..*start].chars().next_back();
            let next = line[start + "rustup".len()..].chars().next();
            let spaced = next.is_none_or(char::is_whitespace);
            boundary(before, &['_', '-', '.'])
                && (spaced || matches!(next, Some('\'' | '"')))
                && (before != Some('/') || spaced)
        })
        .collect()
}

pub(super) fn rustup_args(line: &str, start: usize) -> Vec<&str> {
    let tail = words(&line[start + "rustup".len()..]);
    let skipped = tail
        .iter()
        .take_while(|raw| {
            let bare = word(raw).bare;
            bare.starts_with('-') && !["--version", "-V", "--help", "-h"].contains(&bare)
        })
        .count();
    tail[skipped..].to_vec()
}

pub(super) fn rustup_benign(args: &[&str]) -> bool {
    let Some(first) = args.first().map(|raw| word(raw).bare) else {
        return false;
    };
    BENIGN.contains(&first)
        || (first == "toolchain"
            && args
                .get(1)
                .is_some_and(|raw| BENIGN_TOOLCHAIN.contains(&word(raw).bare)))
}

pub(super) fn rustup_sites(line_no: usize, line: &str, strict: bool, out: &mut Vec<Site>) {
    for start in rustup_starts(line) {
        let args = rustup_args(line, start);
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
                out.push(site(Tool::Rust, command.form, line_no, &value).at(start));
            }
        }
    }
}
