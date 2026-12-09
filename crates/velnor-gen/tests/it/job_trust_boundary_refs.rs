// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! Reads of the `needs` and `steps` contexts in workflow expressions, in every spelling: `needs.X.outputs.Y`,
//! `needs['X'].outputs['Y']`, `toJSON(needs.X.outputs)`, `toJSON(needs)`, `needs.*.outputs`, an index that is
//! not a literal. The text is lowercased: contexts and ids are case-insensitive.

use serde_json::Value;

/// One read. `id` is the job or step that is read (`None` for any of them), `output` the output that is read
/// (`None` for any of them).
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Read {
    pub(crate) id: Option<String>,
    pub(crate) output: Option<String>,
}

enum Accessor {
    Name(String),
    Any,
}

fn is_id(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

fn accessor(rest: &str) -> Option<(Accessor, &str)> {
    let rest = rest.trim_start();
    if let Some(after) = rest.strip_prefix('.') {
        let after = after.trim_start();
        if let Some(after) = after.strip_prefix('*') {
            return Some((Accessor::Any, after));
        }
        let length = after.bytes().take_while(|byte| is_id(*byte)).count();
        return (length > 0).then(|| (Accessor::Name(after[..length].to_owned()), &after[length..]));
    }
    let after = rest.strip_prefix('[')?.trim_start();
    let literal = after.strip_prefix('\'').and_then(|inside| inside.split_once('\''));
    match literal.and_then(|(name, tail)| Some((name, tail.trim_start().strip_prefix(']')?))) {
        Some((name, tail)) => Some((Accessor::Name(name.to_owned()), tail)),
        None => Some((Accessor::Any, "")),
    }
}

fn name_of(accessor: Accessor) -> Option<String> {
    match accessor {
        Accessor::Name(name) => Some(name),
        Accessor::Any => None,
    }
}

/// The read that follows a context word. A property that carries no output (`result` of a job, `outcome` and
/// `conclusion` of a step) is not a read; anything else that is not an `outputs` access reads every output.
fn read_after(rest: &str, clean: &[&str]) -> Option<Read> {
    let Some((first, after)) = accessor(rest) else {
        return Some(Read { id: None, output: None });
    };
    let id = name_of(first);
    let Some((second, after)) = accessor(after) else {
        return Some(Read { id, output: None });
    };
    match name_of(second).as_deref() {
        Some(property) if clean.contains(&property) => None,
        Some("outputs") => Some(Read { id, output: accessor(after).and_then(|(third, _)| name_of(third)) }),
        _ => Some(Read { id, output: None }),
    }
}

/// The reads of one context (`needs` or `steps`) in a piece of expression text. The word counts only as a whole
/// word that is not a property of another context.
pub(crate) fn reads_in(expression: &str, context: &str, clean: &[&str]) -> Vec<Read> {
    let lower = expression.to_ascii_lowercase();
    let mut reads = Vec::new();
    let mut from = 0;
    while let Some(found) = lower[from..].find(context) {
        let at = from + found;
        from = at + context.len();
        let before = lower[..at].bytes().next_back();
        let after = lower.as_bytes().get(from);
        if before.is_some_and(|byte| is_id(byte) || byte == b'.') || after.is_some_and(|byte| is_id(*byte)) {
            continue;
        }
        reads.extend(read_after(&lower[from..], clean));
    }
    reads
}

/// The expression text of a string: what is inside each `${{ }}` (an unterminated one runs to the end), or the
/// whole string for an `if`, which is an expression without the braces.
fn expressions(text: &str, whole: bool) -> Vec<&str> {
    if whole {
        return vec![text];
    }
    let mut found = Vec::new();
    let mut rest = text;
    while let Some((_, after)) = rest.split_once("${{") {
        let (inside, next) = after.split_once("}}").unwrap_or((after, ""));
        found.push(inside);
        rest = next;
    }
    found
}

fn collect(value: &Value, key: &str, context: &str, clean: &[&str], reads: &mut Vec<Read>) {
    match value {
        Value::String(text) => reads.extend(expressions(text, key == "if").into_iter().flat_map(|expression| reads_in(expression, context, clean))),
        Value::Array(items) => items.iter().for_each(|item| collect(item, key, context, clean, reads)),
        Value::Object(fields) => fields.iter().for_each(|(name, field)| collect(field, name, context, clean, reads)),
        _ => {}
    }
}

/// Every read of a context anywhere in a job (or any part of it): all string values, never the keys.
pub(crate) fn reads_of(value: &Value, context: &str, clean: &[&str]) -> Vec<Read> {
    let mut reads = Vec::new();
    collect(value, "", context, clean, &mut reads);
    reads
}

pub(crate) const NEEDS: (&str, &[&str]) = ("needs", &["result"]);
pub(crate) const JOBS: (&str, &[&str]) = ("jobs", &["result"]);
pub(crate) const STEPS: (&str, &[&str]) = ("steps", &["outcome", "conclusion"]);
