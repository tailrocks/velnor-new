// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::gitleaks::{is_inert_program, mentions_gitleaks};
use super::gitleaks_flow::{contains_dynamic, inert_allowed, is_redirect_token, statements};
use super::gitleaks_redirect::standard_fds_trusted;
use super::gitleaks_subst::substitution_bodies;
use super::shell_commands;

const SHELL_PROGRAMS: &str = "ash bash dash fish ksh mise mksh runuser sh su zsh";

fn program_name(token: &str) -> &str {
    token.rsplit('/').next().unwrap_or(token)
}

fn program_token(token: &str) -> &str {
    token.trim_start_matches(['(', '&', '!', '{'])
}

fn is_var_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

fn references_variable(token: &str, name: &str) -> bool {
    let mut cursor = 0;
    while let Some(offset) = token[cursor..].find('$') {
        let start = cursor + offset + 1;
        let rest = &token[start..];
        if let Some(braced) = rest.strip_prefix('{') {
            if let Some(tail) = braced.strip_prefix(name)
                && tail
                    .chars()
                    .next()
                    .is_some_and(|character| matches!(character, '}' | ':' | '-' | '+' | '=' | '?'))
            {
                return true;
            }
        } else if let Some(tail) = rest.strip_prefix(name)
            && !tail.chars().next().is_some_and(is_var_char)
        {
            return true;
        }
        cursor = start;
    }
    false
}

fn references_tainted(token: &str, tainted: &[String]) -> bool {
    tainted.iter().any(|name| references_variable(token, name))
}

fn extend_tainted(statements: &[&str], tainted: &mut Vec<String>) {
    let mut bindings = Vec::new();
    for statement in statements {
        for command in shell_commands(statement) {
            bindings.extend(command.env);
        }
    }
    loop {
        let before = tainted.len();
        for (name, value) in &bindings {
            if !tainted.contains(name)
                && (mentions_gitleaks(value)
                    || tainted
                        .iter()
                        .any(|tainted_name| references_variable(value, tainted_name)))
            {
                tainted.push(name.clone());
            }
        }
        if tainted.len() == before {
            break;
        }
    }
}

fn attached_script<'a>(name: &str, token: &'a str) -> Option<&'a str> {
    if let Some(value) = token.strip_prefix("--command=") {
        return Some(value);
    }
    let rest = token.strip_prefix('-')?;
    if matches!(name, "pwsh" | "powershell") {
        let lower = rest.to_ascii_lowercase();
        if let Some(tail) = lower.strip_prefix("command") {
            if tail.is_empty() {
                return None;
            }
            let body = &rest[rest.len() - tail.len()..];
            return Some(body);
        }
        let body = rest.strip_prefix('c').or_else(|| rest.strip_prefix('C'))?;
        return (!body.is_empty()).then_some(body);
    }
    let position = rest.find('c')?;
    let prefix = &rest[..position];
    if !prefix
        .chars()
        .all(|character| character.is_ascii_lowercase())
    {
        return None;
    }
    let body = &rest[position + 1..];
    (!body.is_empty()).then_some(body)
}

fn shell_script_flag(token: &str) -> bool {
    let Some(flags) = token.strip_prefix('-') else {
        return false;
    };
    !flags.starts_with('-')
        && !flags.is_empty()
        && flags
            .chars()
            .all(|character| character.is_ascii_lowercase())
        && flags.contains('c')
}

fn script_unhardened(script: &str, mentions: bool, tainted: &[String]) -> bool {
    references_tainted(script, tainted) || command_dynamic(script, mentions, tainted)
}

fn shell_scripts(name: &str, arguments: &[String], mentions: bool, tainted: &[String]) -> bool {
    let pwsh = matches!(name, "pwsh" | "powershell");
    let mut script_mode = false;
    let mut skip_value = false;
    let mut index = 0;
    while let Some(argument) = arguments.get(index) {
        if skip_value {
            skip_value = false;
            index += 1;
            continue;
        }
        if is_redirect_token(argument) {
            index += 1;
            continue;
        }
        if let Some(body) = attached_script(name, argument) {
            if script_unhardened(body, mentions, tainted) {
                return true;
            }
            return false;
        }
        if argument == "-c"
            || (pwsh
                && (argument.eq_ignore_ascii_case("-c")
                    || argument.eq_ignore_ascii_case("-command")))
        {
            script_mode = true;
            index += 1;
            continue;
        }
        if argument.starts_with('-') {
            if !pwsh && shell_script_flag(argument) {
                script_mode = true;
            }
            if matches!(argument.as_str(), "-o" | "-O" | "--rcfile" | "--init-file") {
                skip_value = true;
            }
            index += 1;
            continue;
        }
        if script_mode {
            return script_unhardened(argument, mentions, tainted);
        }
        index += 1;
    }
    false
}

fn wrapper_operand_dynamic(
    name: &str,
    arguments: &[String],
    index: usize,
    tainted: &[String],
) -> bool {
    if !matches!(name, "command" | "builtin" | "env") {
        return false;
    }
    let mut cursor = index + 1;
    while let Some(argument) = arguments.get(cursor) {
        if argument == "--" {
            cursor += 1;
            break;
        }
        if argument.starts_with('-') && argument != "-" {
            if matches!(name, "command" | "builtin")
                && (argument.contains('v') || argument.contains('V'))
            {
                return false;
            }
            cursor += 1;
            continue;
        }
        if name == "env" && argument.contains('=') {
            cursor += 1;
            continue;
        }
        break;
    }
    arguments
        .get(cursor)
        .is_some_and(|operand| contains_dynamic(operand) || references_tainted(operand, tainted))
}

fn scripts_dynamic(arguments: &[String], mentions: bool, tainted: &[String]) -> bool {
    for (index, token) in arguments.iter().enumerate() {
        let name = program_name(program_token(token));
        if name == "eval" {
            let script = arguments[index + 1..].join(" ");
            if script_unhardened(&script, mentions, tainted) {
                return true;
            }
        } else if name == "trap" {
            if let Some(handler) = arguments[index + 1..]
                .iter()
                .find(|argument| !argument.starts_with('-'))
                && script_unhardened(handler, mentions, tainted)
            {
                return true;
            }
        } else if (SHELL_PROGRAMS.split(' ').any(|shell| shell == name)
            || matches!(name, "pwsh" | "powershell"))
            && (arguments[index + 1..]
                .iter()
                .any(|argument| references_tainted(argument, tainted))
                || shell_scripts(name, &arguments[index + 1..], mentions, tainted))
        {
            return true;
        }
    }
    false
}

fn segment_dynamic(argv: &[String], allow_inert: bool, mentions: bool, tainted: &[String]) -> bool {
    if !mentions {
        return false;
    }
    let Some((index, token)) = argv
        .iter()
        .enumerate()
        .find(|(_, token)| !is_redirect_token(token))
    else {
        return false;
    };
    if contains_dynamic(token) {
        return true;
    }
    let inert = is_inert_program(argv);
    if inert && !allow_inert && argv.iter().any(|token| references_tainted(token, tainted)) {
        return true;
    }
    let name = program_name(program_token(token));
    if wrapper_operand_dynamic(name, argv, index, tainted) {
        return true;
    }
    if scripts_dynamic(argv, mentions, tainted) {
        return true;
    }
    let joined = argv.join(" ");
    substitution_bodies(&joined)
        .iter()
        .any(|body| script_unhardened(body, mentions, tainted))
}

fn command_dynamic(command: &str, inherited_mentions: bool, inherited_tainted: &[String]) -> bool {
    let mentions = inherited_mentions || mentions_gitleaks(command);
    if !mentions {
        return false;
    }
    let statements = statements(command);
    let mut tainted = inherited_tainted.to_vec();
    extend_tainted(&statements, &mut tainted);
    let trust_standard_fds = standard_fds_trusted(&statements);
    statements.iter().any(|statement| {
        let allow_inert = inert_allowed(statement, trust_standard_fds);
        shell_commands(statement)
            .iter()
            .any(|segment| segment_dynamic(&segment.argv, allow_inert, mentions, &tainted))
    })
}

pub(super) fn dynamic_unhardened(command: &str) -> bool {
    command_dynamic(command, mentions_gitleaks(command), &[])
}
