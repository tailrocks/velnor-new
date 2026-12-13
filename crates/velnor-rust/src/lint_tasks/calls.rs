// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use toml::Value;

pub(crate) enum Call {
    Task(String),
    Pattern(String),
}

#[derive(Default)]
pub(crate) struct Declared {
    pub(crate) tools: Vec<String>,
    pub(crate) file: bool,
    pub(crate) extends: bool,
    pub(crate) calls: Vec<(&'static str, Call)>,
}

const PATTERN_CHARS: [char; 4] = ['*', '?', '[', '{'];

impl Call {
    fn of(name: &str) -> Self {
        if name.contains(PATTERN_CHARS) {
            Self::Pattern(name.to_owned())
        } else {
            Self::Task(name.to_owned())
        }
    }
}

fn first_word(value: Option<&Value>) -> Vec<Call> {
    match value {
        Some(Value::String(text)) => text
            .split_whitespace()
            .next()
            .map(Call::of)
            .into_iter()
            .collect(),
        Some(Value::Array(items)) => items
            .iter()
            .flat_map(|item| first_word(Some(item)))
            .collect(),
        _ => Vec::new(),
    }
}

fn named(entry: &toml::Table) -> Vec<Call> {
    first_word(entry.get("task"))
        .into_iter()
        .chain(first_word(entry.get("tasks")))
        .collect()
}

fn dependencies(value: Option<&Value>) -> Vec<Call> {
    match value {
        Some(Value::Table(entry)) => {
            let calls = named(entry);
            if calls.is_empty() {
                let keys: Vec<&str> = entry.keys().map(String::as_str).collect();
                vec![Call::Pattern(format!("{{ {} }}", keys.join(", ")))]
            } else {
                calls
            }
        }
        Some(Value::Array(items)) => items
            .iter()
            .flat_map(|item| dependencies(Some(item)))
            .collect(),
        other => first_word(other),
    }
}

fn run_calls(value: Option<&Value>) -> Vec<Call> {
    match value {
        Some(Value::Table(entry)) => named(entry),
        Some(Value::Array(items)) => items
            .iter()
            .flat_map(|item| run_calls(Some(item)))
            .collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn declared(value: &Value) -> Declared {
    let Some(entry) = value.as_table() else {
        return Declared::default();
    };
    let tagged = ["depends", "depends_post"].into_iter().flat_map(|key| {
        dependencies(entry.get(key))
            .into_iter()
            .map(move |call| (key, call))
    });
    Declared {
        tools: entry
            .get("tools")
            .and_then(Value::as_table)
            .map_or_default(|tools| tools.keys().cloned().collect()),
        file: entry.contains_key("file"),
        extends: entry.contains_key("extends"),
        calls: tagged
            .chain(
                run_calls(entry.get("run"))
                    .into_iter()
                    .map(|call| ("run", call)),
            )
            .collect(),
    }
}
