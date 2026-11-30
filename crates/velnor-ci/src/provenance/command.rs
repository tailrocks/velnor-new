// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

pub(super) struct SupportedCommand<'a> {
    pub(super) manifest: Option<&'a str>,
    pub(super) package: Option<&'a str>,
}

pub(super) fn parse_command(argv: &[String]) -> Option<SupportedCommand<'_>> {
    let program = Path::new(argv.first()?).file_name()?.to_str()?;
    let words: Vec<&str> = argv.iter().skip(1).map(String::as_str).collect();
    let (workspace, mut tail) = match (program, words.as_slice()) {
        ("cargo", ["check", rest @ ..]) => (false, rest),
        ("cargo-clippy", ["clippy", rest @ ..]) => (true, rest),
        _ => return None,
    };
    let mut manifest = None;
    if let ["--manifest-path", value, rest @ ..] = tail {
        if value.is_empty() || value.starts_with('-') {
            return None;
        }
        manifest = Some(*value);
        tail = rest;
    }
    let package = if workspace {
        tail = tail.strip_prefix(&["--workspace", "--all-targets", "--locked"])?;
        None
    } else {
        let ["-p", name, "--locked", rest @ ..] = tail else {
            return None;
        };
        if name.is_empty() || name.starts_with('-') {
            return None;
        }
        tail = rest;
        Some(*name)
    };
    if tail.first() == Some(&"--message-format=json-render-diagnostics") {
        tail = &tail[1..];
    }
    if workspace {
        if let ["--features", value, rest @ ..] = tail {
            if value.is_empty() || value.starts_with('-') {
                return None;
            }
            tail = rest;
        }
        if tail != ["--", "-D", "warnings"] {
            return None;
        }
    } else if !tail.is_empty() {
        return None;
    }
    Some(SupportedCommand { manifest, package })
}

pub(crate) fn direct_named_check(argv: &[String]) -> bool {
    parse_command(argv).is_some_and(|command| command.package.is_some())
}

pub(crate) fn native_argv(argv: &[String]) -> Option<Vec<String>> {
    let command = parse_command(argv)?;
    if command.package.is_some() {
        Some(argv[1..].to_vec())
    } else {
        Some(
            std::iter::once("check".to_owned())
                .chain(argv[2..argv.len() - 3].iter().cloned())
                .collect(),
        )
    }
}
