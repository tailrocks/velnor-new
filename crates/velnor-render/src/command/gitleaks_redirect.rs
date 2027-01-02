// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::gitleaks_flow::{contains_dynamic, is_redirect_token, skip_shell};
use super::shell_commands;

const FD_REBIND_PROGRAMS: &str = "eval source . trap";
const FD_OPERAND_PROGRAMS: &str = "exec eval source . trap";

fn program_name(token: &str) -> &str {
    token.rsplit('/').next().unwrap_or(token)
}

fn program_token(token: &str) -> &str {
    token.trim_start_matches(['(', '&', '!', '{'])
}

fn read_target(bytes: &[u8], mut index: usize) -> Option<&[u8]> {
    while index < bytes.len() && matches!(bytes[index], b' ' | b'\t') {
        index += 1;
    }
    let start = index;
    while index < bytes.len()
        && !matches!(
            bytes[index],
            b' ' | b'\t' | b'\r' | b'\n' | b';' | b'|' | b'&' | b'<' | b'>'
        )
    {
        index += 1;
    }
    (index > start).then_some(&bytes[start..index])
}

fn benign_target(bytes: &[u8]) -> bool {
    let mut target = bytes;
    while matches!(target.first(), Some(b'"' | b'\'')) {
        target = &target[1..];
    }
    while matches!(target.last(), Some(b'"' | b'\'')) {
        target = &target[..target.len() - 1];
    }
    matches!(target, b"/dev/null" | b"/dev/tty")
}

fn skip_fd_duplication(bytes: &[u8], mut index: usize) -> usize {
    if bytes.get(index) == Some(&b'-') {
        return index + 1;
    }
    let start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    if index > start { index } else { start }
}

pub(super) fn redirects_to_file(command: &str, trust_standard_fds: bool) -> bool {
    let bytes = command.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if let Some(next) = skip_shell(bytes, index) {
            index = next;
            continue;
        }
        let byte = bytes[index];
        if byte == b'&' && bytes.get(index + 1) == Some(&b'>') {
            let mut cursor = index + 2;
            while cursor < bytes.len() && bytes[cursor] == b'>' {
                cursor += 1;
            }
            let file = read_target(bytes, cursor).is_some_and(|target| !benign_target(target));
            if file {
                return true;
            }
            index = cursor;
            continue;
        }
        if byte == b'>' {
            let mut cursor = index + 1;
            if bytes.get(cursor) == Some(&b'>') {
                cursor += 1;
            }
            if bytes.get(cursor) == Some(&b'|') {
                cursor += 1;
            }
            if bytes.get(cursor) == Some(&b'&') {
                let target = cursor + 1;
                let after = skip_fd_duplication(bytes, target);
                if after > target {
                    let digits = &bytes[target..after];
                    if digits == b"-" || (trust_standard_fds && matches!(digits, b"1" | b"2")) {
                        index = after;
                        continue;
                    }
                    return true;
                }
                if read_target(bytes, target).is_some_and(|target| !benign_target(target)) {
                    return true;
                }
                index = target;
                continue;
            }
            if read_target(bytes, cursor).is_some_and(|target| !benign_target(target)) {
                return true;
            }
            index = cursor;
            continue;
        }
        if byte == b'<' {
            let mut cursor = index + 1;
            if bytes.get(cursor) == Some(&b'<') {
                while cursor < bytes.len() && bytes[cursor] == b'<' {
                    cursor += 1;
                }
                index = cursor;
                continue;
            }
            if bytes.get(cursor) == Some(&b'&') {
                index = skip_fd_duplication(bytes, cursor + 1);
                continue;
            }
            index = cursor;
            continue;
        }
        index += 1;
    }
    false
}

fn command_operand_exec(arguments: &[String]) -> bool {
    let mut index = 0;
    while let Some(argument) = arguments.get(index) {
        if argument == "--" {
            index += 1;
            break;
        }
        if argument.starts_with('-') && argument != "-" {
            if argument.contains('v') || argument.contains('V') {
                return false;
            }
            index += 1;
            continue;
        }
        break;
    }
    arguments.get(index).is_some_and(|operand| {
        let name = program_name(program_token(operand));
        FD_OPERAND_PROGRAMS
            .split(' ')
            .any(|candidate| candidate == name)
            || contains_dynamic(operand)
    })
}

fn command_rebinds_fds(argv: &[String]) -> bool {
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
    let name = program_name(program_token(token));
    if FD_REBIND_PROGRAMS
        .split(' ')
        .any(|candidate| candidate == name)
    {
        return true;
    }
    matches!(name, "command" | "builtin") && command_operand_exec(&argv[index + 1..])
}

pub(super) fn standard_fds_trusted(statements: &[&str]) -> bool {
    !statements.iter().any(|statement| {
        redirects_to_file(statement, true)
            || shell_commands(statement)
                .iter()
                .any(|command| command_rebinds_fds(&command.argv))
    })
}
