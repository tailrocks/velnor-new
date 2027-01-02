// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::shell_commands;

#[must_use]
pub fn mentions_word(command: &str, word: &str) -> bool {
    command
        .split(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '/' | '.'))
        })
        .any(|token| {
            let name = token.rsplit('/').next().unwrap_or(token);
            name == word || name.starts_with(&format!("{word}-"))
        })
}

#[must_use]
pub fn mentions_prettier(command: &str) -> bool {
    shell_commands(command).iter().any(|segment| {
        segment.argv.iter().any(|token| {
            let name = token.rsplit('/').next().unwrap_or(token);
            name == "prettier" || name.starts_with("prettier-")
        })
    })
}

#[must_use]
pub fn runs_oxc(command: &str) -> bool {
    command
        .split(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '/' | '.'))
        })
        .any(|token| {
            let name = token.rsplit('/').next().unwrap_or(token);
            matches!(name, "tsrs" | "oxlint" | "oxlint-tsgolint" | "oxfmt")
                || name.starts_with("oxlint-")
                || name.starts_with("tsrs-")
        })
}

#[must_use]
pub fn oxc_threads_over_cap(command: &str, cap: u16) -> Option<u64> {
    for segment in shell_commands(command) {
        let line = segment.argv.join(" ");
        if !runs_oxc(&line) {
            continue;
        }
        let mut index = 0;
        while index < segment.argv.len() {
            let arg = &segment.argv[index];
            let value = if let Some(value) = arg.strip_prefix("--threads=") {
                Some(value)
            } else if arg == "--threads" {
                index += 1;
                segment.argv.get(index).map(String::as_str)
            } else {
                None
            };
            if let Some(value) = value
                && let Ok(threads) = value.parse::<u64>()
                && (threads == 0 || threads > u64::from(cap))
            {
                return Some(threads);
            }
            index += 1;
        }
    }
    None
}

const GITLEAKS_SCAN_COMMANDS: &[&str] = &["git", "dir", "detect", "protect", "stdin"];
const GITLEAKS_VALUE_FLAGS: &[&str] = &[
    "--config",
    "-c",
    "--log-level",
    "--log-opts",
    "--source",
    "--report-format",
    "--report-path",
    "--exit-code",
    "--baseline-path",
    "--config-path",
];

fn basename(token: &str) -> &str {
    token.rsplit('/').next().unwrap_or(token)
}

fn gitleaks_arguments(argv: &[String]) -> Option<&[String]> {
    let (first, rest) = argv.split_first()?;
    (basename(first) == "gitleaks").then_some(rest)
}

fn gitleaks_scan_arguments(arguments: &[String]) -> bool {
    let mut index = 0;
    while index < arguments.len() {
        let arg = arguments[index].as_str();
        if arg == "--" {
            let next = arguments.get(index + 1).map(String::as_str);
            return next.is_some_and(|next| GITLEAKS_SCAN_COMMANDS.contains(&next));
        }
        if GITLEAKS_VALUE_FLAGS.contains(&arg) {
            index += 2;
            continue;
        }
        if arg.starts_with('-') {
            index += 1;
            continue;
        }
        return GITLEAKS_SCAN_COMMANDS.contains(&arg);
    }
    false
}

fn gitleaks_ignore_allow(arguments: &[String]) -> bool {
    arguments.iter().any(|arg| {
        arg == "--ignore-gitleaks-allow"
            || arg
                .strip_prefix("--ignore-gitleaks-allow=")
                .is_some_and(|value| {
                    !matches!(value.to_ascii_lowercase().as_str(), "false" | "0" | "no")
                })
    })
}

fn gitleaks_diff_only(arguments: &[String]) -> bool {
    arguments.iter().any(|arg| {
        matches!(arg.as_str(), "--diff" | "--staged" | "--pre-commit") || arg.starts_with("--diff=")
    })
}

fn gitleaks_segment_unhardened(argv: &[String]) -> bool {
    let Some(arguments) = gitleaks_arguments(argv) else {
        return false;
    };
    gitleaks_scan_arguments(arguments)
        && (!gitleaks_ignore_allow(arguments) || gitleaks_diff_only(arguments))
}

#[must_use]
pub fn gitleaks_unhardened(command: &str) -> bool {
    shell_commands(command)
        .iter()
        .any(|segment| gitleaks_segment_unhardened(&segment.argv))
}
