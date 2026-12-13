// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::Token;

pub(super) struct ModulePaths<'a> {
    pub(super) explicit: Vec<&'a str>,
    pub(super) conventional: bool,
    pub(super) conditional: bool,
}

impl<'a> ModulePaths<'a> {
    pub(super) fn of(before: &[Token<'a>]) -> Self {
        let mut pending: Vec<_> = attributes(before)
            .into_iter()
            .map(|attribute| (attribute, false))
            .collect();
        let mut explicit = Vec::new();
        let mut conventional = true;
        while let Some((attribute, is_conditional)) = pending.pop() {
            match attribute {
                [Token::Ident("path"), Token::Punct('='), Token::Str(path)] => {
                    explicit.push(*path);
                    if !is_conditional {
                        conventional = false;
                        break;
                    }
                }
                [
                    Token::Ident("cfg_attr"),
                    Token::Punct('('),
                    args @ ..,
                    Token::Punct(')'),
                ] => {
                    pending.extend(
                        arguments(args)
                            .into_iter()
                            .skip(1)
                            .rev()
                            .map(|arg| (arg, true)),
                    );
                }
                _ => {}
            }
        }
        explicit.sort_unstable();
        explicit.dedup();
        let conditional = explicit.len() > 1 || conventional && !explicit.is_empty();
        Self {
            explicit,
            conventional,
            conditional,
        }
    }
}

fn attributes<'t, 'a>(before: &'t [Token<'a>]) -> Vec<&'t [Token<'a>]> {
    let mut before = match before {
        [previous @ .., Token::Ident("pub")] => previous,
        [.., Token::Punct(')')] => matching_open(before, '(', ')')
            .and_then(|start| match &before[..start] {
                [previous @ .., Token::Ident("pub")] => Some(previous),
                _ => None,
            })
            .unwrap_or(before),
        _ => before,
    };
    let mut found = Vec::new();
    loop {
        match before {
            [previous @ .., Token::Doc { .. }] => before = previous,
            [.., Token::Punct(']')] => {
                let Some(start) = matching_open(before, '[', ']') else {
                    break;
                };
                let [previous @ .., Token::Punct('#')] = &before[..start] else {
                    break;
                };
                found.push(&before[start + 1..before.len() - 1]);
                before = previous;
            }
            _ => break,
        }
    }
    found
}

fn arguments<'t, 'a>(tokens: &'t [Token<'a>]) -> Vec<&'t [Token<'a>]> {
    let mut args = Vec::new();
    let mut start = 0;
    let mut depth = 0_usize;
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::Punct('(' | '[' | '{') => depth += 1,
            Token::Punct(')' | ']' | '}') => depth = depth.saturating_sub(1),
            Token::Punct(',') if depth == 0 => {
                args.push(&tokens[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    args.push(&tokens[start..]);
    args
}

fn matching_open(tokens: &[Token<'_>], open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    for (at, token) in tokens.iter().enumerate().rev() {
        match token {
            Token::Punct(punct) if *punct == close => depth += 1,
            Token::Punct(punct) if *punct == open => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}
