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

#[must_use]
pub fn include_form<'t>(argument: &[Token<'t>]) -> Include<'t> {
    match argument {
        [Token::Str(literal), ..] => Include::Literal(literal),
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
        ] => match (*variable, literals(rest)) {
            ("CARGO_MANIFEST_DIR", Some(joined)) => Include::ManifestDir(joined),
            ("OUT_DIR", Some(joined)) if !joined.split('/').any(|part| part == "..") => {
                Include::Output
            }
            _ => Include::Unresolved,
        },
        _ => Include::Unresolved,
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
            [Token::Punct(')'), ..] | [Token::Punct(','), Token::Punct(')'), ..] => {
                return Some(joined);
            }
            _ => return None,
        }
    }
}

fn literal_path(literal: &str) -> Option<&str> {
    (!literal.contains('\\')).then_some(literal)
}
