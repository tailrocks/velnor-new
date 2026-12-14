// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde_json::Value;

const HOLE_MARKERS: [&str; 2] = ["{id}", "{n}"];
const LABELS: [&str; 2] = ["name", "id"];

struct Tables {
    families: BTreeSet<&'static str>,
    envs: BTreeSet<&'static str>,
    ifs: BTreeSet<&'static str>,
    withs: BTreeSet<&'static str>,
    directories: BTreeSet<&'static str>,
}

fn rows(text: &'static str) -> BTreeSet<&'static str> {
    text.lines().filter(|line| !line.is_empty()).collect()
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| Tables {
        families: rows(include_str!("../data/job-trust/families.txt")),
        envs: rows(include_str!("../data/job-trust/envs.txt")),
        ifs: rows(include_str!("../data/job-trust/ifs.txt")),
        withs: rows(include_str!("../data/job-trust/withs.txt")),
        directories: rows(include_str!("../data/job-trust/dirs.txt")),
    })
}

pub(crate) fn template(text: &str) -> Option<String> {
    if HOLE_MARKERS.iter().any(|marker| text.contains(marker)) {
        return None;
    }
    let identifier = |character: char| character.is_ascii_alphanumeric() || matches!(character, '_' | '-');
    let mut out = String::new();
    let mut rest = text;
    'scan: while let Some(character) = rest.chars().next() {
        for prefix in ["steps.", "needs.", "matrix."] {
            if let Some(tail) = rest.strip_prefix(prefix) {
                let length: usize = tail.chars().take_while(|c| identifier(*c)).map(char::len_utf8).sum();
                if length > 0 {
                    out.push_str(prefix);
                    out.push_str("{id}");
                    rest = &tail[length..];
                    continue 'scan;
                }
            }
        }
        if character.is_ascii_digit() {
            out.push_str("{n}");
            rest = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        } else {
            out.push(character);
            rest = &rest[character.len_utf8()..];
        }
    }
    Some(out)
}

fn scalar(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

pub(crate) fn family(step: &Value) -> String {
    match step["uses"].as_str() {
        Some(uses) => uses.to_owned(),
        None => step["run"]
            .as_str()
            .unwrap_or_default()
            .split_whitespace()
            .take(3)
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn signature(step: &Value) -> String {
    let mut keys = Vec::new();
    for (key, value) in step.as_object().into_iter().flatten() {
        match key.as_str() {
            label if LABELS.contains(&label) => {}
            "env" | "with" => keys.extend(value.as_object().into_iter().flatten().map(|(name, _)| format!("{key}:{name}"))),
            other => keys.push(other.to_owned()),
        }
    }
    keys.sort();
    keys.join(",")
}

fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r")
}

fn row_in(row: Option<String>, table: &BTreeSet<&'static str>, missing: &mut Vec<String>, kind: &str) {
    match row.map(|row| escaped(&row)) {
        Some(row) if table.contains(row.as_str()) => {}
        Some(row) => missing.push(format!("{kind}: {row}")),
        None => missing.push(format!("{kind}: a value that contains a hole marker")),
    }
}

pub(crate) fn missing_rows(step: &Value) -> Vec<String> {
    let tables = tables();
    let mut missing = Vec::new();
    if !step.is_object() {
        return vec!["a step that is not a mapping".to_owned()];
    }
    let family_row = escaped(&format!("{}\t{}", family(step), signature(step)));
    if !tables.families.contains(family_row.as_str()) {
        missing.push(format!("families: {family_row}"));
    }
    for (name, value) in step["env"].as_object().into_iter().flatten() {
        row_in(template(&scalar(value)).map(|text| format!("{name}={text}")), &tables.envs, &mut missing, "envs");
    }
    let action = step["uses"].as_str().and_then(|uses| uses.split('@').next()).unwrap_or_default();
    for (name, value) in step["with"].as_object().into_iter().flatten() {
        row_in(template(&scalar(value)).map(|text| format!("{action}.{name}={text}")), &tables.withs, &mut missing, "withs");
    }
    if !step["if"].is_null() {
        row_in(template(&scalar(&step["if"])), &tables.ifs, &mut missing, "ifs");
    }
    if !step["working-directory"].is_null() && !tables.directories.contains(scalar(&step["working-directory"]).as_str()) {
        missing.push(format!("dirs: {}", step["working-directory"]));
    }
    if !step["continue-on-error"].is_null() && step["continue-on-error"] != true {
        missing.push(format!("continue-on-error: {}", step["continue-on-error"]));
    }
    if !step["timeout-minutes"].is_null() && step["timeout-minutes"] != 30 {
        missing.push(format!("timeout-minutes: {}", step["timeout-minutes"]));
    }
    missing
}

pub(crate) fn has_plumbing_shape(step: &Value) -> bool {
    missing_rows(step).is_empty()
}
