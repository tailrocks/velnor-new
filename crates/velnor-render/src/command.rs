// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod ansi_c;
mod checks;
mod gitleaks;
mod gitleaks_dynamic;
mod gitleaks_flow;
mod gitleaks_redirect;
mod gitleaks_subst;
mod segment;

pub use checks::{
    argv_oxc_threads_over_cap, argv_runs_oxc, mentions_prettier, mentions_word,
    oxc_threads_over_cap, runs_oxc,
};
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

struct PieceBuilder {
    out: Vec<Piece>,
    token: String,
    start: Option<usize>,
    end: usize,
    redirection: bool,
}

impl PieceBuilder {
    fn push(&mut self, character: char, byte: usize, next_end: usize) {
        self.token.push(character);
        self.start.get_or_insert(byte);
        self.end = next_end;
        self.redirection = false;
    }

    fn flush(&mut self) {
        if let Some(begin) = self.start.take() {
            self.out.push(Piece::Word(
                std::mem::take(&mut self.token),
                begin,
                self.end,
            ));
        }
        self.redirection = false;
    }

    fn separator(&mut self) {
        self.flush();
        self.out.push(Piece::Separator);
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

fn quoted_step(
    characters: &[(usize, char)],
    index: &mut usize,
    quote: &mut Option<char>,
    builder: &mut PieceBuilder,
) {
    let Some(active) = *quote else {
        return;
    };
    let (byte, character) = characters[*index];
    let width = character.len_utf8();
    if character == '\\' && active == '"' {
        if let Some(skip) = escaped_newline(characters, *index) {
            *index += skip;
            return;
        }
        if let Some((next_end, next)) = escaped_character(characters, *index)
            && matches!(next, '$' | '`' | '"' | '\\')
        {
            builder.push(next, byte, next_end);
            *index += 2;
            return;
        }
        builder.push('\\', byte, byte + width);
        *index += 1;
        return;
    }
    if character == active {
        *quote = None;
        builder.start.get_or_insert(byte);
        builder.end = byte + width;
        builder.redirection = false;
        *index += 1;
        return;
    }
    builder.push(character, byte, byte + width);
    *index += 1;
}

fn pieces(input: &str) -> Vec<Piece> {
    let characters: Vec<(usize, char)> = input.char_indices().collect();
    let mut builder = PieceBuilder {
        out: Vec::new(),
        token: String::new(),
        start: None,
        end: 0,
        redirection: false,
    };
    let mut quote: Option<char> = None;
    let mut continued_pipe = false;
    let mut index = 0;
    while index < characters.len() {
        if quote.is_some() {
            quoted_step(&characters, &mut index, &mut quote, &mut builder);
            continue;
        }
        let (byte, character) = characters[index];
        let width = character.len_utf8();
        let next = characters.get(index + 1).map(|(_, c)| *c);
        if character == '#' && builder.token.is_empty() && builder.start.is_none() {
            while index < characters.len() && characters[index].1 != '\n' {
                index += 1;
            }
            continued_pipe = false;
            continue;
        }
        match character {
            '$' if next == Some('\'') => {
                continued_pipe = false;
                builder.redirection = false;
                ansi_c::step(&characters, &mut index, &mut builder);
            }
            '\'' | '"' => {
                continued_pipe = false;
                builder.redirection = false;
                quote = Some(character);
                builder.start.get_or_insert(byte);
                builder.end = byte + width;
                index += 1;
            }
            '\\' => {
                continued_pipe = false;
                builder.redirection = false;
                if let Some(skip) = escaped_newline(&characters, index) {
                    index += skip;
                } else if let Some((next_end, next)) = escaped_character(&characters, index) {
                    builder.push(next, byte, next_end);
                    index += 2;
                } else {
                    index += 1;
                }
            }
            ' ' | '\t' | '\r' => {
                builder.flush();
                index += 1;
            }
            '\n' if continued_pipe => {
                builder.flush();
                index += 1;
            }
            '\n' | ';' => {
                continued_pipe = false;
                builder.separator();
                index += 1;
            }
            '&' => {
                continued_pipe = false;
                if builder.redirection || (builder.token.is_empty() && next == Some('>')) {
                    builder.push('&', byte, byte + width);
                    index += 1;
                } else {
                    builder.separator();
                    index += if next == Some('&') { 2 } else { 1 };
                }
            }
            '|' => {
                continued_pipe = next != Some('|');
                builder.redirection = false;
                builder.separator();
                index += if matches!(next, Some('|' | '&')) {
                    2
                } else {
                    1
                };
            }
            _ => {
                continued_pipe = false;
                builder.push(character, byte, byte + width);
                builder.redirection = matches!(character, '<' | '>');
                index += 1;
            }
        }
    }
    builder.flush();
    builder.out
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

#[must_use]
pub fn shell_commands(input: &str) -> Vec<ShellCommand> {
    shell_spans(input)
        .iter()
        .map(|segment| segment::parse_segment(segment))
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
