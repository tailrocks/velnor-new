// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod checks;
mod gitleaks;

pub use checks::{mentions_prettier, mentions_word, oxc_threads_over_cap, runs_oxc};
pub use gitleaks::{gitleaks_argv_unhardened, gitleaks_unhardened};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCommand {
    pub env: Vec<(String, String)>,
    pub argv: Vec<String>,
    pub exported: bool,
}

enum Piece {
    Word(String, usize, usize),
    Separator,
}

fn assignment(token: &str) -> Option<(&str, &str)> {
    let (name, value) = token.split_once('=')?;
    let mut chars = name.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_')
        || !chars.all(|character| character.is_ascii_alphanumeric() || character == '_')
    {
        return None;
    }
    Some((name, value))
}

fn flush(out: &mut Vec<Piece>, token: &mut String, start: &mut Option<usize>, end: usize) {
    if let Some(begin) = start.take() {
        out.push(Piece::Word(std::mem::take(token), begin, end));
    }
}

fn escaped_newline(characters: &[(usize, char)], index: usize) -> Option<usize> {
    match characters.get(index + 1).map(|(_, character)| *character) {
        Some('\n') => Some(2),
        Some('\r') if characters.get(index + 2).map(|(_, character)| *character) == Some('\n') => {
            Some(3)
        }
        _ => None,
    }
}

fn escaped_character(characters: &[(usize, char)], index: usize) -> Option<(usize, char)> {
    let &(next_byte, next) = characters.get(index + 1)?;
    Some((next_byte + next.len_utf8(), next))
}

fn pieces(input: &str) -> Vec<Piece> {
    let characters: Vec<(usize, char)> = input.char_indices().collect();
    let mut out = Vec::new();
    let mut token = String::new();
    let mut start: Option<usize> = None;
    let mut end = 0;
    let mut quote: Option<char> = None;
    let mut index = 0;
    while index < characters.len() {
        let (byte, character) = characters[index];
        if let Some(active) = quote {
            if character == '\\' && active == '"' {
                if let Some(skip) = escaped_newline(&characters, index) {
                    index += skip;
                    continue;
                }
                if let Some((next_end, next)) = escaped_character(&characters, index) {
                    token.push(next);
                    start.get_or_insert(byte);
                    end = next_end;
                    index += 2;
                    continue;
                }
            }
            if character == active {
                quote = None;
                start.get_or_insert(byte);
                end = byte + character.len_utf8();
                index += 1;
                continue;
            }
            token.push(character);
            start.get_or_insert(byte);
            end = byte + character.len_utf8();
            index += 1;
            continue;
        }
        match character {
            '\'' | '"' => {
                quote = Some(character);
                start.get_or_insert(byte);
                end = byte + character.len_utf8();
                index += 1;
            }
            '\\' => {
                if let Some(skip) = escaped_newline(&characters, index) {
                    index += skip;
                } else if let Some((next_end, next)) = escaped_character(&characters, index) {
                    token.push(next);
                    start.get_or_insert(byte);
                    end = next_end;
                    index += 2;
                } else {
                    index += 1;
                }
            }
            ' ' | '\t' | '\r' => {
                flush(&mut out, &mut token, &mut start, end);
                index += 1;
            }
            '\n' | ';' => {
                flush(&mut out, &mut token, &mut start, end);
                out.push(Piece::Separator);
                index += 1;
            }
            '&' if characters.get(index + 1).map(|(_, c)| *c) == Some('&') => {
                flush(&mut out, &mut token, &mut start, end);
                out.push(Piece::Separator);
                index += 2;
            }
            '|' => {
                flush(&mut out, &mut token, &mut start, end);
                out.push(Piece::Separator);
                index += if characters.get(index + 1).map(|(_, c)| *c) == Some('|') {
                    2
                } else {
                    1
                };
            }
            _ => {
                token.push(character);
                start.get_or_insert(byte);
                end = byte + character.len_utf8();
                index += 1;
            }
        }
    }
    flush(&mut out, &mut token, &mut start, end);
    out
}

#[must_use]
pub fn shell_spans(input: &str) -> Vec<Vec<(String, usize, usize)>> {
    let mut segments = Vec::new();
    let mut current = Vec::new();
    for piece in pieces(input) {
        match piece {
            Piece::Word(word, start, end) => current.push((word, start, end)),
            Piece::Separator => {
                if !current.is_empty() {
                    segments.push(std::mem::take(&mut current));
                }
            }
        }
    }
    if !current.is_empty() {
        segments.push(current);
    }
    segments
}

fn parse_segment(tokens: &[(String, usize, usize)]) -> ShellCommand {
    let words: Vec<&str> = tokens.iter().map(|(word, _, _)| word.as_str()).collect();
    let mut env = Vec::new();
    let mut index = 0;
    let mut collect = |index: &mut usize| {
        while let Some(word) = words.get(*index)
            && let Some((name, value)) = assignment(word)
        {
            env.push((name.to_owned(), value.to_owned()));
            *index += 1;
        }
    };
    collect(&mut index);
    if words.get(index) == Some(&"export") {
        index += 1;
        collect(&mut index);
        return ShellCommand {
            env,
            argv: words
                .get(index..)
                .unwrap_or_default()
                .iter()
                .map(|word| (*word).to_owned())
                .collect(),
            exported: true,
        };
    }
    if words.get(index) == Some(&"env") {
        index += 1;
        while let Some(word) = words.get(index) {
            if *word == "--" {
                index += 1;
                break;
            }
            if matches!(*word, "-u" | "--unset") {
                index += 2;
                continue;
            }
            if word.starts_with('-') {
                index += 1;
                continue;
            }
            if let Some((name, value)) = assignment(word) {
                env.push((name.to_owned(), value.to_owned()));
                index += 1;
                continue;
            }
            break;
        }
    }
    ShellCommand {
        env,
        argv: words
            .get(index..)
            .unwrap_or_default()
            .iter()
            .map(|word| (*word).to_owned())
            .collect(),
        exported: false,
    }
}

#[must_use]
pub fn shell_commands(input: &str) -> Vec<ShellCommand> {
    shell_spans(input)
        .iter()
        .map(|segment| parse_segment(segment))
        .collect()
}

#[must_use]
pub fn merge_env(base: &[(String, String)], extra: &[(String, String)]) -> Vec<(String, String)> {
    let mut merged = base.to_vec();
    for (key, value) in extra {
        if let Some(entry) = merged
            .iter_mut()
            .find(|(existing, _)| existing.eq_ignore_ascii_case(key))
        {
            entry.1.clone_from(value);
        } else {
            merged.push((key.clone(), value.clone()));
        }
    }
    merged
}

#[must_use]
pub fn env_get<'a>(env: &'a [(String, String)], key: &str) -> Option<&'a str> {
    env.iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, value)| value.as_str())
}

#[must_use]
pub fn truthy_value(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

#[must_use]
pub fn is_sccache_program(value: &str) -> bool {
    value
        .split_whitespace()
        .next()
        .and_then(|program| program.rsplit('/').next())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("sccache") || name.eq_ignore_ascii_case("sccache.exe")
        })
}

#[must_use]
pub fn is_rustc_wrapper_key(key: &str) -> bool {
    matches!(
        key.to_ascii_uppercase().as_str(),
        "RUSTC_WRAPPER"
            | "RUSTC_WORKSPACE_WRAPPER"
            | "CARGO_BUILD_RUSTC_WRAPPER"
            | "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER"
    )
}

#[must_use]
pub fn env_sets_sccache(env: &[(String, String)]) -> bool {
    env.iter()
        .any(|(key, value)| is_rustc_wrapper_key(key) && is_sccache_program(value))
}

fn config_sets_sccache(config: &str) -> bool {
    let Some((key, value)) = config.split_once('=') else {
        return false;
    };
    let key = key
        .trim()
        .trim_matches(['"', '\''])
        .to_ascii_lowercase()
        .replace('_', "-");
    let value = value.trim().trim_matches(['"', '\'']);
    matches!(
        key.as_str(),
        "build.rustc-wrapper" | "build.rustc-workspace-wrapper"
    ) && is_sccache_program(value)
}

#[must_use]
pub fn argv_sets_sccache(argv: &[String]) -> bool {
    let mut index = 0;
    while index < argv.len() {
        let arg = &argv[index];
        let config = if arg == "--config" {
            index += 1;
            argv.get(index).map(String::as_str)
        } else {
            arg.strip_prefix("--config=")
        };
        if let Some(config) = config
            && config_sets_sccache(config)
        {
            return true;
        }
        index += 1;
    }
    false
}
