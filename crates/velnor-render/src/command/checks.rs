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
