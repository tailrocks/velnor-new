// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Context {
    Secrets,
    Steps,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Ref {
    Named(Context, String),
    Whole(Context),
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn literal(text: &str) -> Option<(String, &str)> {
    let quote = text.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    let mut value = String::new();
    let mut rest = &text[1..];
    while let Some(index) = rest.find(quote) {
        value.push_str(&rest[..index]);
        rest = &rest[index + 1..];
        if rest.starts_with(quote) {
            value.push(quote);
            rest = &rest[1..];
        } else {
            return Some((value, rest));
        }
    }
    None
}

fn accessor(after: &str) -> Option<String> {
    let after = after.trim_start();
    if let Some(dotted) = after.strip_prefix('.') {
        let dotted = dotted.trim_start();
        let name: String = dotted.chars().take_while(|c| ident_char(*c)).collect();
        return (!name.is_empty()).then(|| name.to_ascii_lowercase());
    }
    let (value, rest) = literal(after.strip_prefix('[')?.trim_start())?;
    rest.trim_start().starts_with(']').then(|| value.to_ascii_lowercase())
}

pub(crate) fn scan(expression: &str) -> Vec<Ref> {
    let mut found = Vec::new();
    let mut rest = expression;
    let mut previous_dot = false;
    while let Some(c) = rest.chars().next() {
        if c == '\'' {
            rest = literal(rest).map_or("", |(_, tail)| tail);
            previous_dot = false;
        } else if ident_char(c) && !c.is_ascii_digit() {
            let end = rest.find(|ch: char| !ident_char(ch)).unwrap_or(rest.len());
            let word = rest[..end].to_ascii_lowercase();
            let context = match word.as_str() {
                "secrets" => Some(Context::Secrets),
                "steps" => Some(Context::Steps),
                _ => None,
            };
            rest = &rest[end..];
            if let (Some(context), false) = (context, previous_dot) {
                found.push(accessor(rest).map_or(Ref::Whole(context), |name| Ref::Named(context, name)));
            }
            previous_dot = false;
        } else {
            previous_dot = c == '.' || (c.is_whitespace() && previous_dot);
            rest = &rest[c.len_utf8()..];
        }
    }
    found
}

fn expressions(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("${{") {
        let body = &rest[start + 3..];
        let end = body.find("}}").unwrap_or(body.len());
        found.push(&body[..end]);
        rest = &body[end..];
    }
    found
}

pub(crate) fn refs(value: &Value, key: Option<&str>, out: &mut Vec<Ref>) {
    match value {
        Value::String(text) => {
            if key == Some("if") {
                out.extend(scan(text));
            } else {
                out.extend(expressions(text).into_iter().flat_map(scan));
            }
        }
        Value::Array(items) => items.iter().for_each(|item| refs(item, key, out)),
        Value::Object(map) => map.iter().for_each(|(name, item)| refs(item, Some(name), out)),
        _ => {}
    }
}

pub(crate) fn refs_of(value: &Value) -> Vec<Ref> {
    let mut out = Vec::new();
    refs(value, None, &mut out);
    out
}
