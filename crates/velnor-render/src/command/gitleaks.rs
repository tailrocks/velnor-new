// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::shell_commands;

const GITLEAKS_SCAN_COMMANDS: &str = "git dir file directory detect protect stdin";
const GITLEAKS_VALUE_FLAGS: &str = "--config -c --log-level -l --log-opts --source -s --report-format -f --report-path -r --report-template --exit-code --baseline-path -b --config-path --gitleaks-ignore-path -i --ignore-file --platform --diagnostics --diagnostics-dir --enable-rule --max-archive-depth --max-decode-depth --max-target-megabytes --timeout";

fn has_flag(flags: &str, flag: &str) -> bool {
    flags.split(' ').any(|candidate| candidate == flag)
}

fn basename(token: &str) -> &str {
    token.rsplit('/').next().unwrap_or(token)
}

fn program_token(token: &str) -> &str {
    token.trim_start_matches(['(', '&', '!'])
}

fn is_gitleaks_program(token: &str) -> bool {
    let token = program_token(token);
    matches!(basename(token), "gitleaks" | "gitleaks.exe")
        && !token.contains("://")
        && !token.starts_with('-')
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
        if has_flag(GITLEAKS_VALUE_FLAGS, arg) {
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
        if has_flag(GITLEAKS_VALUE_FLAGS, arg) {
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
        .any(|positional| has_flag(GITLEAKS_SCAN_COMMANDS, positional))
    {
        return false;
    }
    let flags = gitleaks_flags(arguments);
    !gitleaks_ignore_allow(&flags) || gitleaks_diff_only(&flags)
}

fn is_name_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
}

fn mentions_gitleaks(token: &str) -> bool {
    token.match_indices("gitleaks").any(|(start, _)| {
        let before = token[..start].chars().next_back();
        let after = token[start + "gitleaks".len()..].chars().next();
        !before.is_some_and(is_name_char) && !after.is_some_and(is_name_char)
    })
}

fn is_reference_token(token: &str) -> bool {
    if token.contains("://") {
        return !token.chars().any(|character| {
            matches!(
                character,
                '"' | '\'' | '`' | '$' | '(' | ')' | ';' | '|' | '&' | '<' | '>' | '\\'
            )
        });
    }
    token.chars().all(|character| {
        character.is_ascii_alphanumeric()
            || matches!(
                character,
                '/' | '.' | '-' | '_' | ':' | '@' | '+' | '~' | '=' | ',' | '%' | '#'
            )
    })
}

fn gitleaks_nested_unhardened(token: &str) -> bool {
    if !mentions_gitleaks(token) {
        return false;
    }
    if token
        .chars()
        .any(|character| character.is_whitespace() || matches!(character, ';' | '|'))
    {
        if gitleaks_unhardened(token) {
            return true;
        }
        return token
            .strip_prefix('-')
            .and_then(|option| option.split_once('='))
            .is_some_and(|(_, value)| gitleaks_unhardened(value));
    }
    !is_reference_token(token)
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
