// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::doc_steps::tokens::Token;

pub(super) fn path_attributes(tokens: &[Token<'_>]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut brace_depth = 0usize;
    let mut at = 0;
    while at < tokens.len() {
        let open = match tokens.get(at..) {
            Some([Token::Punct('#'), Token::Punct('['), ..]) => Some(at + 1),
            Some([Token::Punct('#'), Token::Punct('!'), Token::Punct('['), ..]) => Some(at + 2),
            _ => None,
        };
        if let Some(open) = open {
            let end = group_end(tokens, open).unwrap_or(tokens.len());
            let mut pending = vec![(open + 1, end)];
            while let Some((start, end)) = pending.pop() {
                match tokens.get(start..) {
                    Some([Token::Ident("path"), Token::Punct('='), ..]) if start + 1 < end => {
                        found.push((start, brace_depth));
                    }
                    Some([Token::Ident("cfg_attr"), Token::Punct('('), ..]) => {
                        let close = group_end(tokens, start + 1).unwrap_or(end).min(end);
                        let mut part = start + 2;
                        let mut cursor = part;
                        let mut predicate = true;
                        while cursor <= close {
                            if cursor == close || matches!(tokens[cursor], Token::Punct(',')) {
                                if !predicate && part < cursor {
                                    pending.push((part, cursor));
                                }
                                predicate = false;
                                part = cursor + 1;
                            } else if matches!(tokens[cursor], Token::Punct('(' | '[' | '{')) {
                                cursor = group_end(tokens, cursor).unwrap_or(close).min(close);
                            }
                            cursor += 1;
                        }
                    }
                    _ => {}
                }
            }
            at = end.saturating_add(1);
            continue;
        }
        match tokens[at] {
            Token::Punct('{') => brace_depth += 1,
            Token::Punct('}') => brace_depth = brace_depth.saturating_sub(1),
            _ => {}
        }
        at += 1;
    }
    found
}

fn group_end(tokens: &[Token<'_>], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        match token {
            Token::Punct('(' | '[' | '{') => depth += 1,
            Token::Punct(')' | ']' | '}') => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}
