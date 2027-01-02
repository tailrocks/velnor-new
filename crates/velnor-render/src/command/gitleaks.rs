// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::gitleaks_dynamic::dynamic_unhardened;
use super::gitleaks_flow::{contains_dynamic, inert_allowed, statements};
use super::gitleaks_redirect::standard_fds_trusted;
use super::gitleaks_subst::substitution_bodies;
use super::shell_commands;

const GITLEAKS_SCAN_COMMANDS: &str = "git dir file directory detect protect stdin";
const GITLEAKS_VALUE_FLAGS: &str = "--config -c --log-level -l --log-opts --source -s --report-format -f --report-path -r --report-template --exit-code --baseline-path -b --config-path --gitleaks-ignore-path -i --ignore-file --platform --diagnostics --diagnostics-dir --enable-rule --max-archive-depth --max-decode-depth --max-target-megabytes --timeout";
const INERT_PROGRAMS: &str = "cat chmod chown cut echo egrep fgrep file gh grep gunzip gzip head jq ln ls mkdir mv printf rm shasum sha256sum stat tail touch tr uniq unzip wc yq";

fn has_flag(flags: &str, flag: &str) -> bool {
    flags.split(' ').any(|candidate| candidate == flag)
}

fn basename(token: &str) -> &str {
    token.rsplit('/').next().unwrap_or(token)
}

fn program_token(token: &str) -> &str {
    token.trim_start_matches(['(', '&', '!'])
}

fn program_name(token: &str) -> &str {
    let name = basename(program_token(token));
    name.strip_suffix(".exe").unwrap_or(name)
}

fn is_gitleaks_name(name: &str) -> bool {
    if matches!(name, "gitleaks" | "gitleaks.exe") {
        return true;
    }
    if let Some(tag) = name.strip_prefix("gitleaks:") {
        return !tag.is_empty();
    }
    name.strip_prefix("gitleaks@")
        .is_some_and(|digest| digest.contains(':'))
}

fn is_gitleaks_program(token: &str) -> bool {
    let token = program_token(token);
    !token.contains("://") && !token.starts_with('-') && is_gitleaks_name(basename(token))
}

fn gh_subcommand(argv: &[String]) -> Option<&str> {
    let mut index = 1;
    while let Some(argument) = argv.get(index) {
        if matches!(argument.as_str(), "-R" | "--repo" | "--hostname") {
            index += 2;
            continue;
        }
        if argument.starts_with('-') {
            index += 1;
            continue;
        }
        return Some(argument);
    }
    None
}

pub(super) fn is_inert_program(argv: &[String]) -> bool {
    let Some(first) = argv.first() else {
        return false;
    };
    let token = program_token(first);
    if token.contains("://") || token.starts_with('-') {
        return false;
    }
    let name = program_name(first);
    if name == "gh" {
        return !gh_subcommand(argv).is_some_and(|argument| {
            matches!(argument, "alias" | "extension" | "extensions" | "ext")
        });
    }
    has_flag(INERT_PROGRAMS, name)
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

fn pflag_bool_enabled(value: &str) -> bool {
    !matches!(value.to_ascii_lowercase().as_str(), "0" | "f" | "false")
}

fn gitleaks_diff_only(flags: &[&str]) -> bool {
    flags.iter().any(|flag| {
        matches!(*flag, "--diff" | "--staged" | "--pre-commit")
            || flag.starts_with("--diff=")
            || flag
                .strip_prefix("--staged=")
                .is_some_and(pflag_bool_enabled)
            || flag
                .strip_prefix("--pre-commit=")
                .is_some_and(pflag_bool_enabled)
    })
}

fn gitleaks_arguments_unhardened(arguments: &[String]) -> bool {
    if arguments.iter().any(|argument| contains_dynamic(argument)) {
        return true;
    }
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

pub(super) fn mentions_gitleaks(token: &str) -> bool {
    token.match_indices("gitleaks").any(|(start, _)| {
        let before = token[..start].chars().next_back();
        let rest = &token[start + "gitleaks".len()..];
        let after = rest.strip_prefix(".exe").unwrap_or(rest).chars().next();
        !before.is_some_and(is_name_char) && !after.is_some_and(is_name_char)
    })
}

fn is_reference_token(token: &str) -> bool {
    if token.contains("://") {
        return !token.chars().any(|character| {
            character.is_whitespace()
                || matches!(
                    character,
                    '"' | '\'' | '`' | '$' | '<' | '>' | '\\' | '|' | '(' | ')'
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

fn inert_argv_unhardened(argv: &[String]) -> bool {
    if !argv.iter().any(|token| mentions_gitleaks(token)) {
        return false;
    }
    let command = argv.join(" ");
    substitution_bodies(&command)
        .iter()
        .any(|body| gitleaks_unhardened(body))
}

fn attached_command(token: &str) -> Option<(&str, &str)> {
    let rest = token.strip_prefix('-')?;
    rest.match_indices("gitleaks").find_map(|(start, _)| {
        let before = rest[..start].chars().next_back()?;
        let after = rest[start + "gitleaks".len()..].chars().next();
        let prefix = &rest[..start];
        ((before.is_ascii_alphanumeric() || before == '-')
            && !after.is_some_and(is_name_char)
            && !prefix.is_empty()
            && prefix
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '-'))
        .then_some((prefix, &rest[start..]))
    })
}

fn attached_allowed(prefix: &str, has_env: bool, has_shell: bool, has_pwsh: bool) -> bool {
    let trimmed = prefix.trim_start_matches('-');
    if has_pwsh && (trimmed.eq_ignore_ascii_case("command") || trimmed.eq_ignore_ascii_case("c")) {
        return true;
    }
    if has_env
        && trimmed.ends_with('S')
        && trimmed[..trimmed.len() - 1]
            .chars()
            .all(|character| matches!(character, 'i' | '0' | 'v'))
    {
        return true;
    }
    has_shell
        && trimmed
            .chars()
            .all(|character| character.is_ascii_lowercase())
        && trimmed.contains('c')
}

fn argv_attached_unhardened(argv: &[String]) -> bool {
    let names: Vec<&str> = argv.iter().map(|token| program_name(token)).collect();
    let has_env = names.contains(&"env");
    let has_shell = names.iter().any(|name| {
        matches!(
            *name,
            "ash"
                | "bash"
                | "dash"
                | "fish"
                | "ksh"
                | "mise"
                | "mksh"
                | "runuser"
                | "sh"
                | "su"
                | "zsh"
        )
    });
    let has_pwsh = names
        .iter()
        .any(|name| matches!(*name, "pwsh" | "powershell"));
    if !(has_env || has_shell || has_pwsh) {
        return false;
    }
    argv.iter().any(|token| {
        let Some((prefix, command)) = attached_command(token) else {
            return false;
        };
        attached_allowed(prefix, has_env, has_shell, has_pwsh) && gitleaks_unhardened(command)
    })
}

fn gitleaks_nested_unhardened(token: &str) -> bool {
    if !mentions_gitleaks(token) || is_reference_token(token) {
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
    true
}

fn is_redirect_token(token: &str) -> bool {
    let token = token.trim_start_matches(|character: char| character.is_ascii_digit());
    token.starts_with('>') || token.starts_with('<') || token.starts_with("&>")
}

fn gitleaks_argv_unhardened_mode(argv: &[String], allow_inert: bool) -> bool {
    if argv_attached_unhardened(argv) {
        return true;
    }
    let Some(start) = argv.iter().position(|token| !is_redirect_token(token)) else {
        return false;
    };
    let argv = &argv[start..];
    let first = &argv[0];
    if is_gitleaks_program(first) {
        return gitleaks_arguments_unhardened(&argv[1..]);
    }
    if allow_inert && is_inert_program(argv) {
        return inert_argv_unhardened(argv);
    }
    if let Some(index) = argv.iter().position(|token| is_gitleaks_program(token)) {
        let nested = argv[..index]
            .iter()
            .chain(&argv[index + 1..])
            .any(|token| gitleaks_nested_unhardened(token));
        return nested || gitleaks_arguments_unhardened(&argv[index + 1..]);
    }
    argv.iter().any(|token| gitleaks_nested_unhardened(token))
}

#[must_use]
pub fn gitleaks_argv_unhardened(argv: &[String]) -> bool {
    gitleaks_argv_unhardened_mode(argv, true)
}

#[must_use]
pub fn gitleaks_unhardened(command: &str) -> bool {
    let statements = statements(command);
    let trust_standard_fds = standard_fds_trusted(&statements);
    let literal = statements.iter().any(|statement| {
        let allow_inert = inert_allowed(statement, trust_standard_fds);
        shell_commands(statement)
            .iter()
            .any(|segment| gitleaks_argv_unhardened_mode(&segment.argv, allow_inert))
    });
    literal || dynamic_unhardened(command)
}
