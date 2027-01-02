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

const GITLEAKS_SCAN_COMMANDS: &[&str] = &[
    "git",
    "dir",
    "file",
    "directory",
    "detect",
    "protect",
    "stdin",
];
const GITLEAKS_VALUE_FLAGS: &[&str] = &[
    "--config",
    "-c",
    "--log-level",
    "-l",
    "--log-opts",
    "--source",
    "-s",
    "--report-format",
    "-f",
    "--report-path",
    "-r",
    "--report-template",
    "--exit-code",
    "--baseline-path",
    "-b",
    "--config-path",
    "--gitleaks-ignore-path",
    "-i",
    "--ignore-file",
    "--platform",
    "--diagnostics",
    "--diagnostics-dir",
    "--enable-rule",
    "--max-archive-depth",
    "--max-decode-depth",
    "--max-target-megabytes",
    "--timeout",
];

fn basename(token: &str) -> &str {
    token.rsplit('/').next().unwrap_or(token)
}

fn is_gitleaks_program(token: &str) -> bool {
    matches!(basename(token), "gitleaks" | "gitleaks.exe")
}

fn gitleaks_positionals(arguments: &[String]) -> Vec<&str> {
    let mut positionals = Vec::new();
    let mut index = 0;
    while index < arguments.len() {
        let arg = arguments[index].as_str();
        if arg == "--" {
            positionals.extend(
                arguments
                    .get(index + 1..)
                    .unwrap_or_default()
                    .iter()
                    .map(String::as_str),
            );
            break;
        }
        if GITLEAKS_VALUE_FLAGS.contains(&arg) {
            index += 2;
            continue;
        }
        if !arg.starts_with('-') {
            positionals.push(arg);
        }
        index += 1;
    }
    positionals
}

fn gitleaks_flags(arguments: &[String]) -> Vec<&str> {
    let mut flags = Vec::new();
    let mut index = 0;
    while index < arguments.len() {
        let arg = arguments[index].as_str();
        if arg == "--" {
            break;
        }
        if GITLEAKS_VALUE_FLAGS.contains(&arg) {
            index += 2;
            continue;
        }
        if arg.starts_with('-') {
            flags.push(arg);
        }
        index += 1;
    }
    flags
}

fn go_bool_true(value: &str) -> bool {
    matches!(value, "1" | "t" | "T" | "true" | "TRUE" | "True")
}

fn gitleaks_ignore_allow(flags: &[&str]) -> bool {
    let mut enabled = false;
    for flag in flags {
        if *flag == "--ignore-gitleaks-allow" {
            enabled = true;
        } else if let Some(value) = flag.strip_prefix("--ignore-gitleaks-allow=") {
            enabled = go_bool_true(value);
        }
    }
    enabled
}

fn gitleaks_diff_only(flags: &[&str]) -> bool {
    flags.iter().any(|flag| {
        matches!(*flag, "--diff" | "--staged" | "--pre-commit") || flag.starts_with("--diff=")
    })
}

fn gitleaks_arguments_unhardened(arguments: &[String]) -> bool {
    let positionals = gitleaks_positionals(arguments);
    if !positionals
        .iter()
        .any(|positional| GITLEAKS_SCAN_COMMANDS.contains(positional))
    {
        return false;
    }
    let flags = gitleaks_flags(arguments);
    !gitleaks_ignore_allow(&flags) || gitleaks_diff_only(&flags)
}

fn mentions_gitleaks(token: &str) -> bool {
    let is_name_char =
        |character: char| character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.');
    token.match_indices("gitleaks").any(|(start, _)| {
        let before = token[..start].chars().next_back();
        let after = token[start + "gitleaks".len()..].chars().next();
        !before.is_some_and(is_name_char) && !after.is_some_and(is_name_char)
    })
}

fn gitleaks_nested_unhardened(token: &str) -> bool {
    if !mentions_gitleaks(token) {
        return false;
    }
    if token
        .chars()
        .any(|character| character.is_whitespace() || matches!(character, ';' | '|' | '&'))
    {
        gitleaks_unhardened(token)
    } else {
        true
    }
}

#[must_use]
pub fn gitleaks_argv_unhardened(argv: &[String]) -> bool {
    if let Some(index) = argv.iter().position(|token| is_gitleaks_program(token)) {
        if argv[..index]
            .iter()
            .any(|token| gitleaks_nested_unhardened(token))
        {
            return true;
        }
        return gitleaks_arguments_unhardened(&argv[index + 1..]);
    }
    argv.iter().any(|token| gitleaks_nested_unhardened(token))
}

#[must_use]
pub fn gitleaks_unhardened(command: &str) -> bool {
    shell_commands(command)
        .iter()
        .any(|segment| gitleaks_argv_unhardened(&segment.argv))
}
