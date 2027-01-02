// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_workflows::{Invoked, invoked};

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

fn command_name(token: &str) -> &str {
    let name = token.rsplit('/').next().unwrap_or(token);
    name.strip_suffix(".exe").unwrap_or(name)
}

fn is_oxc_token(token: &str) -> bool {
    let name = command_name(token);
    let name = name.split('@').next().unwrap_or(name);
    matches!(name, "tsrs" | "oxlint" | "oxlint-tsgolint" | "oxfmt")
        || name.starts_with("oxlint-")
        || name.starts_with("tsrs-")
}

const INERT_PROGRAMS: &str =
    "cat cut echo egrep fgrep git grep head jq ls printf rg stat tail tr uniq wc which";

fn mentions_oxc_text(text: &str) -> bool {
    text.split(|character: char| {
        !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '/' | '.'))
    })
    .any(is_oxc_token)
}

fn is_inert_program(name: &str) -> bool {
    INERT_PROGRAMS.split(' ').any(|program| program == name)
}

fn shell_quote(word: &str) -> String {
    if word.is_empty() {
        return "''".to_owned();
    }
    if word
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "_@%+=:,./-".contains(character))
    {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

fn is_redirect_token(token: &str) -> bool {
    let token = token.trim_start_matches(|character: char| character.is_ascii_digit());
    token.starts_with('>') || token.starts_with('<') || token.starts_with("&>")
}

fn redirect_operator(token: &str) -> bool {
    let token = token.trim_start_matches(|character: char| character.is_ascii_digit());
    token.starts_with(['<', '>', '&']) && token.trim_start_matches(['<', '>', '&', '|']).is_empty()
}

fn skip_leading_redirections(mut argv: &[String]) -> &[String] {
    while let Some(first) = argv.first() {
        if !is_redirect_token(first) {
            break;
        }
        argv = &argv[1..];
        if redirect_operator(first) {
            argv = argv.get(1..).unwrap_or_default();
        }
    }
    argv
}

fn command_runs_oxc(words: &[String]) -> bool {
    let Some((first, args)) = words.split_first() else {
        return false;
    };
    if is_oxc_token(first) {
        return true;
    }
    if is_inert_program(command_name(first)) {
        return false;
    }
    args.iter().any(|word| mentions_oxc_text(word))
}

fn invoked_runs_oxc(call: &Invoked) -> bool {
    match call {
        Invoked::Command(words) => command_runs_oxc(words),
        Invoked::Opaque(words) => words.iter().any(|word| mentions_oxc_text(word)),
    }
}

#[must_use]
pub fn argv_runs_oxc(argv: &[String]) -> bool {
    let argv = skip_leading_redirections(argv);
    if argv.is_empty() {
        return false;
    }
    let script = argv
        .iter()
        .map(|word| shell_quote(word))
        .collect::<Vec<_>>()
        .join(" ");
    invoked(&script).iter().any(invoked_runs_oxc)
}

#[must_use]
pub fn runs_oxc(command: &str) -> bool {
    shell_commands(command)
        .iter()
        .any(|segment| argv_runs_oxc(&segment.argv))
}

#[must_use]
pub fn argv_oxc_threads_over_cap(argv: &[String], cap: u16) -> Option<u64> {
    if !argv_runs_oxc(argv) {
        return None;
    }
    let mut index = 0;
    while index < argv.len() {
        let arg = &argv[index];
        let value = if let Some(value) = arg.strip_prefix("--threads=") {
            Some(value)
        } else if arg == "--threads" {
            index += 1;
            argv.get(index).map(String::as_str)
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
    None
}

#[must_use]
pub fn oxc_threads_over_cap(command: &str, cap: u16) -> Option<u64> {
    shell_commands(command)
        .iter()
        .find_map(|segment| argv_oxc_threads_over_cap(&segment.argv, cap))
}
