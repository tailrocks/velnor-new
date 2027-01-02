// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::gitleaks_redirect::redirects_to_file;
use super::shell_commands;

const SAFE_PIPELINE_CONSUMERS: &str = "cat grep jq sort";

fn program_name(token: &str) -> &str {
    token.rsplit('/').next().unwrap_or(token)
}

fn program_token(token: &str) -> &str {
    token.trim_start_matches(['(', '&', '!', '{'])
}

pub(super) fn is_redirect_token(token: &str) -> bool {
    let token = token.trim_start_matches(|character: char| character.is_ascii_digit());
    token.starts_with('>') || token.starts_with('<') || token.starts_with("&>")
}

fn stage_has_execution_syntax(stage: &str) -> bool {
    let bytes = stage.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index = skip_escape(bytes, index),
            b'\'' => index = skip_quoted(bytes, index, false),
            b'$' if bytes.get(index + 1) == Some(&b'\'') => {
                index = skip_quoted(bytes, index + 1, true);
            }
            b'"' => {
                let mut cursor = index + 1;
                while cursor < bytes.len() {
                    match bytes[cursor] {
                        b'\\' => cursor = skip_escape(bytes, cursor),
                        b'`' => return true,
                        b'$' if bytes.get(cursor + 1) == Some(&b'(') => return true,
                        b'"' => {
                            cursor += 1;
                            break;
                        }
                        _ => cursor += 1,
                    }
                }
                index = cursor;
            }
            b'`' | b'(' | b')' | b'{' | b'}' => return true,
            _ => index += 1,
        }
    }
    false
}

fn sort_argument_literal(argument: &str) -> bool {
    !argument.chars().any(|character| {
        matches!(
            character,
            '$' | '`' | '*' | '?' | '[' | ']' | '{' | '}' | '~'
        )
    })
}

fn safe_sort_options(arguments: &[String]) -> bool {
    for argument in arguments {
        if !sort_argument_literal(argument) {
            return false;
        }
        if argument == "--" {
            return true;
        }
        if let Some(long) = argument.strip_prefix("--") {
            let name = long.split('=').next().unwrap_or("");
            if "output".starts_with(name) || "compress-program".starts_with(name) {
                return false;
            }
        }
        if let Some(flags) = argument.strip_prefix('-')
            && !flags.starts_with('-')
            && flags.contains('o')
        {
            return false;
        }
    }
    true
}

fn safe_consumer(stage: &str) -> bool {
    if stage_has_execution_syntax(stage) {
        return false;
    }
    let commands = shell_commands(stage);
    if commands.len() != 1 {
        return false;
    }
    let Some(command) = commands.into_iter().next() else {
        return false;
    };
    let Some((index, token)) = command
        .argv
        .iter()
        .enumerate()
        .find(|(_, token)| !is_redirect_token(token))
    else {
        return false;
    };
    let name = program_name(program_token(token));
    if !SAFE_PIPELINE_CONSUMERS
        .split(' ')
        .any(|candidate| candidate == name)
    {
        return false;
    }
    name != "sort" || safe_sort_options(&command.argv[index + 1..])
}

fn skip_escape(bytes: &[u8], index: usize) -> usize {
    index + 1 + usize::from(index + 1 < bytes.len())
}

fn skip_quoted(bytes: &[u8], start: usize, ansi: bool) -> usize {
    let quote = bytes[start];
    let mut cursor = start + 1;
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if ansi && byte == b'\\' {
            cursor = skip_escape(bytes, cursor);
            continue;
        }
        if byte == quote {
            return cursor + 1;
        }
        cursor += 1;
    }
    bytes.len()
}

fn skip_double(bytes: &[u8], start: usize) -> usize {
    let mut cursor = start + 1;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\' => cursor = skip_escape(bytes, cursor),
            b'"' => return cursor + 1,
            _ => cursor += 1,
        }
    }
    bytes.len()
}

pub(super) fn skip_shell(bytes: &[u8], index: usize) -> Option<usize> {
    match bytes[index] {
        b'\\' => Some(skip_escape(bytes, index)),
        b'\'' => Some(skip_quoted(bytes, index, false)),
        b'"' => Some(skip_double(bytes, index)),
        b'$' if bytes.get(index + 1) == Some(&b'\'') => Some(skip_quoted(bytes, index + 1, true)),
        _ => None,
    }
}

fn pipeline_stages(command: &str) -> Vec<&str> {
    let bytes = command.as_bytes();
    let mut stages = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        if let Some(next) = skip_shell(bytes, index) {
            index = next;
            continue;
        }
        if bytes[index] == b'|' {
            if bytes.get(index + 1) == Some(&b'|') {
                index += 2;
            } else {
                stages.push(&command[start..index]);
                index += if bytes.get(index + 1) == Some(&b'&') {
                    2
                } else {
                    1
                };
                start = index;
            }
            continue;
        }
        index += 1;
    }
    stages.push(&command[start..]);
    stages
}

fn comment_start(bytes: &[u8], index: usize) -> bool {
    index == 0
        || matches!(
            bytes[index - 1],
            b' ' | b'\t' | b'\r' | b'\n' | b';' | b'&' | b'|' | b'(' | b')' | b'{' | b'}'
        )
}

pub(super) fn statements(command: &str) -> Vec<&str> {
    let bytes = command.as_bytes();
    let mut statements = Vec::new();
    let mut start = 0;
    let mut index = 0;
    let mut redirection = false;
    let mut continued_pipe = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(next) = skip_shell(bytes, index) {
            redirection = false;
            continued_pipe = false;
            index = next;
            continue;
        }
        if byte == b'#' && comment_start(bytes, index) {
            redirection = false;
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            continue;
        }
        match byte {
            b' ' | b'\t' => {
                redirection = false;
                index += 1;
            }
            b'|' => {
                if bytes.get(index + 1) == Some(&b'|') {
                    statements.push(&command[start..index]);
                    index += 2;
                    start = index;
                    continued_pipe = false;
                } else {
                    index += if bytes.get(index + 1) == Some(&b'&') {
                        2
                    } else {
                        1
                    };
                    continued_pipe = true;
                }
                redirection = false;
            }
            b'&' => {
                if bytes.get(index + 1) == Some(&b'&') {
                    statements.push(&command[start..index]);
                    index += 2;
                    start = index;
                } else if bytes.get(index + 1) == Some(&b'>') || redirection {
                    index += 1;
                } else {
                    statements.push(&command[start..index]);
                    index += 1;
                    start = index;
                }
                redirection = false;
                continued_pipe = false;
            }
            b';' | b'\r' => {
                statements.push(&command[start..index]);
                index += 1;
                start = index;
                redirection = false;
                continued_pipe = false;
            }
            b'\n' => {
                if !continued_pipe {
                    statements.push(&command[start..index]);
                    start = index + 1;
                    redirection = false;
                }
                index += 1;
            }
            _ => {
                redirection = matches!(byte, b'<' | b'>');
                continued_pipe = false;
                index += 1;
            }
        }
    }
    statements.push(&command[start..]);
    statements
}

pub(super) fn contains_dynamic(token: &str) -> bool {
    token.contains('$') || token.contains('`')
}

pub(super) fn inert_allowed(command: &str, trust_standard_fds: bool) -> bool {
    let stages = pipeline_stages(command);
    stages.iter().skip(1).all(|stage| safe_consumer(stage))
        && !redirects_to_file(command, trust_standard_fds)
}
