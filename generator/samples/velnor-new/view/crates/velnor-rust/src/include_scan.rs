// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::doc_steps::tokens::Token;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Include<'t> {
    Literal(&'t str),
    ManifestDir(String),
    Output,
    Unresolved,
}

const MANIFEST_DIR: &str = "CARGO_MANIFEST_DIR";

#[must_use]
pub fn include_form<'t>(argument: &[Token<'t>]) -> Include<'t> {
    let argument = arguments(argument);
    if let [Token::Str(literal)] | [Token::Str(literal), Token::Punct(',')] = argument {
        return Include::Literal(literal);
    }
    match env_concat(argument).map(|(variable, rest)| (variable, literals(rest))) {
        Some((MANIFEST_DIR, Some(joined))) => Include::ManifestDir(joined),
        Some(("OUT_DIR", Some(joined))) if !joined.split('/').any(|part| part == "..") => {
            Include::Output
        }
        _ => Include::Unresolved,
    }
}

#[must_use]
pub fn manifest_anchored(argument: &[Token<'_>]) -> bool {
    env_concat(argument).is_some_and(|(variable, _)| variable == MANIFEST_DIR)
}

fn arguments<'a, 't>(tokens: &'a [Token<'t>]) -> &'a [Token<'t>] {
    let mut depth = 1usize;
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::Punct('(' | '[' | '{') => depth += 1,
            Token::Punct(')' | ']' | '}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return &tokens[..index];
                }
            }
            _ => {}
        }
    }
    tokens
}

fn env_concat<'a, 't>(argument: &'a [Token<'t>]) -> Option<(&'t str, &'a [Token<'t>])> {
    match argument {
        [
            Token::Ident("concat"),
            Token::Punct('!'),
            Token::Punct('('),
            Token::Ident("env"),
            Token::Punct('!'),
            Token::Punct('('),
            Token::Str(variable),
            Token::Punct(')'),
            rest @ ..,
        ] => Some((variable, rest)),
        _ => None,
    }
}

fn literals(rest: &[Token<'_>]) -> Option<String> {
    let mut joined = String::new();
    let mut rest = rest;
    loop {
        match rest {
            [Token::Punct(','), Token::Str(literal), tail @ ..] => {
                joined.push_str(literal_path(literal)?);
                rest = tail;
            }
            [Token::Punct(')'), tail @ ..] | [Token::Punct(','), Token::Punct(')'), tail @ ..]
                if tail.is_empty() || tail == [Token::Punct(',')] =>
            {
                return Some(joined);
            }
            _ => return None,
        }
    }
}

fn literal_path(literal: &str) -> Option<&str> {
    (!literal.contains('\\')).then_some(literal)
}
