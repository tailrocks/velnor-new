// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

#[derive(Debug, PartialEq)]
pub(crate) enum Token {
    Ident(String),
    Literal(String),
    Dot,
    Open,
    Other,
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-')
}

fn tokenize(chars: &[char], start: usize, bare: bool) -> (Vec<Token>, usize) {
    let mut tokens = Vec::new();
    let mut at = start;
    while at < chars.len() {
        let c = chars[at];
        if c == '}' && chars.get(at + 1) == Some(&'}') && !bare {
            return (tokens, at + 2);
        }
        at += 1;
        if c == '\'' {
            let mut text = String::new();
            while at < chars.len() {
                at += 1;
                if chars[at - 1] != '\'' {
                    text.push(chars[at - 1]);
                } else if chars.get(at) == Some(&'\'') {
                    text.push('\'');
                    at += 1;
                } else {
                    break;
                }
            }
            tokens.push(Token::Literal(text));
        } else if word(c) {
            let mut text = String::from(c);
            while at < chars.len() && word(chars[at]) {
                text.push(chars[at]);
                at += 1;
            }
            tokens.push(Token::Ident(text));
        } else if c == '.' {
            tokens.push(Token::Dot);
        } else if c == '[' {
            tokens.push(Token::Open);
        } else if !c.is_whitespace() {
            tokens.push(Token::Other);
        }
    }
    (tokens, at)
}

fn expressions_of(text: &str, bare: bool, found: &mut Vec<Vec<Token>>) {
    let chars: Vec<char> = text.chars().collect();
    if bare {
        found.push(tokenize(&chars, 0, true).0);
        return;
    }
    let mut at = 0;
    while let Some(open) = (at..chars.len().saturating_sub(2)).find(|&i| chars[i..i + 3] == ['$', '{', '{']) {
        let (tokens, end) = tokenize(&chars, open + 3, false);
        found.push(tokens);
        at = end;
    }
}

fn collect(value: &Value, bare: bool, found: &mut Vec<Vec<Token>>) {
    match value {
        Value::String(text) => expressions_of(text, bare, found),
        Value::Array(items) => items.iter().for_each(|item| collect(item, false, found)),
        Value::Object(map) => map.iter().for_each(|(key, item)| collect(item, key == "if", found)),
        _ => {}
    }
}

pub(crate) fn expressions(value: &Value) -> Vec<Vec<Token>> {
    let mut found = Vec::new();
    collect(value, false, &mut found);
    found
}

fn roots<'a>(tokens: &'a [Token], name: &'a str) -> impl Iterator<Item = &'a [Token]> {
    (0..tokens.len()).filter_map(move |at| match &tokens[at] {
        Token::Ident(ident)
            if ident.eq_ignore_ascii_case(name) && (at == 0 || tokens[at - 1] != Token::Dot) =>
        {
            Some(&tokens[at + 1..])
        }
        _ => None,
    })
}

pub(crate) fn names_secrets(tokens: &[Token]) -> bool {
    roots(tokens, "secrets").next().is_some()
}

pub(crate) fn names_step(tokens: &[Token], id: &str) -> bool {
    roots(tokens, "steps").any(|rest| match rest {
        [Token::Dot, Token::Ident(ident), ..] | [Token::Open, Token::Literal(ident), ..] => {
            ident.eq_ignore_ascii_case(id)
        }
        _ => true,
    })
}

fn secret_roots(tokens: &[Token]) -> impl Iterator<Item = Option<&str>> {
    roots(tokens, "secrets").map(|rest| match rest {
        [Token::Dot, Token::Ident(name), ..] | [Token::Open, Token::Literal(name), ..] => {
            Some(name.as_str())
        }
        _ => None,
    })
}

pub(crate) fn secrets_named(tokens: &[Token]) -> Vec<String> {
    secret_roots(tokens).flatten().map(str::to_owned).collect()
}

pub(crate) fn names_key_secret(tokens: &[Token], keys: &[String]) -> bool {
    secret_roots(tokens)
        .any(|name| name.is_none_or(|name| keys.iter().any(|key| key.eq_ignore_ascii_case(name))))
}

pub(crate) fn names_token_output(tokens: &[Token]) -> bool {
    tokens.windows(3).any(|window| match window {
        [Token::Ident(group), Token::Dot, Token::Ident(name)]
        | [Token::Ident(group), Token::Open, Token::Literal(name)] => {
            group.eq_ignore_ascii_case("outputs") && name.eq_ignore_ascii_case("token")
        }
        _ => false,
    })
}

pub(crate) fn names_step_exactly(tokens: &[Token], id: &str) -> bool {
    roots(tokens, "steps").any(|rest| match rest {
        [Token::Dot, Token::Ident(ident), ..] | [Token::Open, Token::Literal(ident), ..] => {
            ident.eq_ignore_ascii_case(id)
        }
        _ => false,
    })
}
