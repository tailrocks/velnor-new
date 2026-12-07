// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

const UNREAD_IGNORE: &str = "# jactionlint ignore=unused-job-output";

use std::collections::BTreeMap;

pub(crate) enum Yaml {
    Str(String),
    Expr(String),
    Unread(String),
    Block(String),
    Int(u64),
    Bool(bool),
    Seq(Vec<Yaml>),
    Map(Vec<(String, Yaml)>),
    Noted(String, Box<Yaml>),
    Trailed(String, Box<Yaml>),
    Shared(Box<Yaml>),
}

#[derive(Default)]
struct Anchors {
    counting: bool,
    uses: BTreeMap<String, usize>,
    names: BTreeMap<String, String>,
}

pub(crate) fn emit(root: &[(String, Yaml)]) -> String {
    let mut anchors = Anchors {
        counting: true,
        ..Anchors::default()
    };
    entries(&mut String::new(), root, 0, &mut anchors);
    anchors.counting = false;
    let mut out = String::new();
    entries(&mut out, root, 0, &mut anchors);
    out
}

fn entries(out: &mut String, items: &[(String, Yaml)], indent: usize, shared: &mut Anchors) {
    for (key, value) in items {
        let value = match value {
            Yaml::Noted(note, inner) => {
                comment(out, note, indent);
                inner
            }
            other => other,
        };
        let ignore = match value {
            Yaml::Unread(_) => Some(UNREAD_IGNORE),
            _ => None,
        };
        if let Some(ignore) = ignore {
            out.push_str(&" ".repeat(indent));
            out.push_str(ignore);
            out.push('\n');
        }
        out.push_str(&" ".repeat(indent));
        out.push_str(&key_text(key));
        out.push(':');
        nested(out, value, indent + 2, shared);
    }
}

fn comment(out: &mut String, note: &str, indent: usize) {
    for line in note.lines() {
        out.push_str(&" ".repeat(indent));
        out.push_str("# ");
        out.push_str(&comment_text(line));
        out.push('\n');
    }
}

fn nested(out: &mut String, value: &Yaml, indent: usize, shared: &mut Anchors) {
    match value {
        Yaml::Map(items) if !items.is_empty() => {
            out.push('\n');
            entries(out, items, indent, shared);
        }
        Yaml::Seq(items) if !items.is_empty() => {
            out.push('\n');
            for item in items {
                let item = match item {
                    Yaml::Noted(note, inner) => {
                        comment(out, note, indent);
                        inner.as_ref()
                    }
                    other => other,
                };
                out.push_str(&" ".repeat(indent));
                out.push('-');
                let mut block = String::new();
                nested(&mut block, item, indent + 2, shared);
                match block.strip_prefix('\n') {
                    Some(rest) => {
                        out.push(' ');
                        out.push_str(&rest[indent + 2..]);
                    }
                    None => out.push_str(&block),
                }
            }
        }
        Yaml::Shared(inner) => {
            let scalar = inline(inner);
            out.push(' ');
            if shared.counting {
                *shared.uses.entry(scalar.clone()).or_default() += 1;
                out.push_str(&scalar);
            } else if shared.uses.get(&scalar).copied().unwrap_or(0) < 2 {
                out.push_str(&scalar);
            } else if let Some(anchor) = shared.names.get(&scalar) {
                out.push('*');
                out.push_str(anchor);
            } else {
                let anchor = format!("velnor_{}", shared.names.len());
                out.push('&');
                out.push_str(&anchor);
                out.push(' ');
                out.push_str(&scalar);
                shared.names.insert(scalar, anchor);
            }
            out.push('\n');
        }
        Yaml::Block(text) if is_plain(text) => {
            block(out, &text.replace("${{", "${{ '${{' }}"), indent);
        }
        Yaml::Block(text) => {
            out.push(' ');
            out.push_str(&scalar(&text.replace("${{", "${{ '${{' }}")));
            out.push('\n');
        }
        Yaml::Str(text) if text.contains('\n') && is_plain(text) => {
            block(out, &text.replace("${{", "${{ '${{' }}"), indent);
        }
        Yaml::Expr(text) if text.contains('\n') && is_plain(text) => block(out, text, indent),
        _ => {
            out.push(' ');
            out.push_str(&inline(value));
            out.push('\n');
        }
    }
}

fn inline(value: &Yaml) -> String {
    match value {
        Yaml::Str(text) => scalar(&text.replace("${{", "${{ '${{' }}")),
        Yaml::Expr(text) | Yaml::Unread(text) | Yaml::Block(text) => scalar(text),
        Yaml::Int(number) => number.to_string(),
        Yaml::Bool(flag) => flag.to_string(),
        Yaml::Seq(_) => "[]".to_owned(),
        Yaml::Map(_) => "{}".to_owned(),
        Yaml::Noted(_, inner) | Yaml::Shared(inner) => inline(inner),
        Yaml::Trailed(note, inner) => format!("{}  # {}", inline(inner), comment_text(note)),
    }
}

fn comment_text(note: &str) -> String {
    note.chars()
        .map(|c| if printable(c) { c } else { ' ' })
        .collect()
}

fn key_text(key: &str) -> String {
    if !key.is_empty()
        && !reserved(key)
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        key.to_owned()
    } else {
        scalar(key)
    }
}

fn scalar(text: &str) -> String {
    if !text.chars().all(printable) {
        return double_quoted(text);
    }
    if plain(text) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "''"))
    }
}

const RESERVED: &[&str] = &[
    "true", "false", "yes", "no", "on", "off", "null", "y", "n", "nan", "inf",
];

fn reserved(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    lower != "on" && RESERVED.contains(&lower.as_str())
}

fn plain(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && !text.ends_with(' ')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " _./@-".contains(c))
        && !RESERVED.contains(&text.to_ascii_lowercase().as_str())
}

fn is_plain(text: &str) -> bool {
    text.chars().all(printable)
}

fn printable(c: char) -> bool {
    matches!(c, '\t' | '\n' | ' '..='~' | '\u{a0}'..='\u{2027}' | '\u{202a}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
}

fn double_quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if !printable(c) => {
                out.push_str("\\u");
                for shift in [12, 8, 4, 0] {
                    out.extend(char::from_digit((u32::from(c) >> shift) & 0xf, 16));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn entry(key: &str, value: Yaml) -> (String, Yaml) {
    (key.to_owned(), value)
}

pub(crate) fn text(value: &str) -> Yaml {
    Yaml::Str(value.to_owned())
}

fn block(out: &mut String, text: &str, indent: usize) {
    out.push_str(" |\n");
    for line in text.lines() {
        out.push_str(&" ".repeat(indent));
        out.push_str(line);
        out.push('\n');
    }
}
