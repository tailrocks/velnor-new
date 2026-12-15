// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsStr;
use std::path::Path;

use serde_json::Value;
use velnor_model::RepoPath;

use crate::golden::{files_under, mismatches, rewrite, update_requested};

const OBJECT_DEPTH: usize = 3;
const ARRAY_DEPTH: usize = 2;

fn indent(depth: usize) -> String {
    "  ".repeat(depth)
}

fn block(value: &Value, depth: usize) -> String {
    match value {
        Value::Object(map) if depth < OBJECT_DEPTH && !map.is_empty() => {
            let lines: Vec<String> = map
                .iter()
                .map(|(key, item)| format!("{}{}: {}", indent(depth + 1), Value::String(key.clone()), block(item, depth + 1)))
                .collect();
            format!("{{\n{}\n{}}}", lines.join(",\n"), indent(depth))
        }
        Value::Array(items) if depth >= ARRAY_DEPTH && !items.is_empty() => {
            let lines: Vec<String> = items.iter().map(|item| format!("{}{item}", indent(depth + 1))).collect();
            format!("[\n{}\n{}]", lines.join(",\n"), indent(depth))
        }
        other => other.to_string(),
    }
}

pub(crate) fn render(value: &Value) -> String {
    format!("{}\n", block(value, 0))
}

pub(crate) fn file(name: &str, value: &Value) -> Result<(RepoPath, String), Box<dyn Error>> {
    Ok((RepoPath::new(format!("{name}.json"))?, render(value)))
}

pub(crate) const UPDATE_SWITCH: &str = "UPDATE_TRUST_SNAPSHOTS";

pub(crate) fn update_decision(requested: Option<&OsStr>, ci: Option<&OsStr>, actions: Option<&OsStr>) -> Result<bool, String> {
    let set = |value: Option<&OsStr>| value.is_some_and(|text| !text.is_empty());
    match (update_requested(requested), set(ci) || set(actions)) {
        (true, true) => Err(format!("{UPDATE_SWITCH} is refused while CI or GITHUB_ACTIONS is set")),
        (requested, _) => Ok(requested),
    }
}

pub(crate) fn update_wanted() -> Result<bool, String> {
    update_decision(
        std::env::var_os(UPDATE_SWITCH).as_deref(),
        std::env::var_os("CI").as_deref(),
        std::env::var_os("GITHUB_ACTIONS").as_deref(),
    )
}

pub(crate) fn compare(dir: &Path, generated: &BTreeMap<RepoPath, String>) -> Result<Vec<String>, Box<dyn Error>> {
    Ok(mismatches("trust snapshots", generated, &files_under(dir)?))
}

pub(crate) fn write(dir: &Path, generated: &BTreeMap<RepoPath, String>) -> Result<(), Box<dyn Error>> {
    rewrite(dir, generated)
}
