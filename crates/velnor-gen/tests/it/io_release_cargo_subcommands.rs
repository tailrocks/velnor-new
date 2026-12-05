// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::mem::take;

use serde_json::Value;
use velnor_release::ReleaseCargo;

use crate::facts::TestResult;
use crate::golden::{sample_dirs, samples};

const DELIMITERS: [char; 7] = [';', '|', '&', '(', ')', '<', '>'];

fn words(script: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut chars = script.chars().peekable();
    while let Some(character) = chars.next() {
        match (quote, character) {
            (Some(open), character) if character == open => quote = None,
            (Some('"'), '\\') => match chars.peek().copied() {
                Some('\n') => {
                    chars.next();
                }
                Some(escaped @ ('"' | '\\' | '$' | '`')) => {
                    chars.next();
                    word.push(escaped);
                }
                _ => word.push('\\'),
            },
            (Some(_), character) => word.push(character),
            (None, '\'' | '"') => quote = Some(character),
            (None, '\\') => {
                if let Some(escaped) = chars.next().filter(|escaped| *escaped != '\n') {
                    word.push(escaped);
                }
            }
            (None, character)
                if character.is_whitespace()
                    || character == '`'
                    || DELIMITERS.contains(&character) =>
            {
                if !word.is_empty() {
                    words.push(take(&mut word));
                }
            }
            (None, character) => word.push(character),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

fn is_cargo(word: &str) -> bool {
    word == "cargo"
        || word.ends_with("/cargo")
        || word == "$CARGO"
        || word
            .strip_prefix("${CARGO")
            .is_some_and(|rest| rest.starts_with(['}', ':', '-', '=', '+', '?']))
}

fn cargo_subcommands(script: &str) -> Vec<String> {
    let words = words(script);
    let mut found = Vec::new();
    for (at, word) in words.iter().enumerate() {
        if word.contains(char::is_whitespace) {
            found.extend(cargo_subcommands(word));
        } else if is_cargo(word) {
            found.push(
                words[at + 1..]
                    .iter()
                    .find(|next| !next.starts_with('+'))
                    .cloned()
                    .unwrap_or_default(),
            );
        }
    }
    found
}

fn run_steps(workflow: &Value) -> Vec<&str> {
    workflow["jobs"]
        .as_object()
        .into_iter()
        .flat_map(|jobs| jobs.values())
        .flat_map(|job| job["steps"].as_array().into_iter().flatten())
        .filter_map(|step| step["run"].as_str())
        .collect()
}

#[test]
fn the_scan_finds_the_cargo_subcommand_after_each_listed_spelling_of_cargo() {
    let cases: &[(&str, &[&str])] = &[
        ("cargo build --release --locked", &["build"]),
        ("cargo +nightly nextest run", &["nextest"]),
        (
            "mise exec 'zig@0.17.1' 'aqua:rust-cross/cargo-zigbuild@0.24.1' -- cargo zigbuild --release",
            &["zigbuild"],
        ),
        ("$CARGO nextest run", &["nextest"]),
        ("\"${CARGO}\" nextest run", &["nextest"]),
        ("${CARGO:-cargo} nextest run", &["nextest"]),
        ("/usr/bin/cargo nextest run", &["nextest"]),
        ("cargo \\\n  nextest run", &["nextest"]),
        ("cargo\tnextest run", &["nextest"]),
        (
            "set -e\ncargo build && (cargo nextest run)",
            &["build", "nextest"],
        ),
        ("env FOO=1 cargo nextest run", &["nextest"]),
        ("command cargo nextest run", &["nextest"]),
        ("exec cargo nextest run", &["nextest"]),
        ("ls | xargs cargo nextest run", &["nextest"]),
        ("bash -c 'cargo nextest run'", &["nextest"]),
        ("sh -c \"cd app && cargo nextest run\"", &["nextest"]),
        ("echo \"$(cargo nextest run)\"", &["nextest"]),
        ("cat <<'EOF' > run.sh\ncargo nextest run\nEOF", &["nextest"]),
        ("c\"\"argo nextest run", &["nextest"]),
        ("c\\argo nextest run", &["nextest"]),
        ("'c'a\"r\"go nextest run", &["nextest"]),
        ("cargo", &[""]),
        (
            "mise install 'aqua:rust-cross/cargo-zigbuild@0.24.1'\necho \"$CARGO_HOME\" ${CARGO_HOME}",
            &[],
        ),
    ];
    for (script, expected) in cases {
        assert_eq!(cargo_subcommands(script), *expected, "{script}");
    }
}

#[test]
fn every_release_sample_runs_only_cargo_subcommands_the_release_cargo_list_names() -> TestResult {
    let allowed: Vec<&str> = ReleaseCargo::ALL
        .iter()
        .map(|cargo| cargo.subcommand())
        .collect();
    let mut checked = 0;
    let mut outside = Vec::new();
    for sample in sample_dirs(&samples())? {
        let release = sample.join("expected/.github/workflows/release.yml");
        if !release.is_file() {
            continue;
        }
        checked += 1;
        let workflow: Value = serde_saphyr::from_str(&fs::read_to_string(&release)?)?;
        let subcommands: Vec<String> = run_steps(&workflow)
            .into_iter()
            .flat_map(cargo_subcommands)
            .collect();
        assert!(
            !subcommands.is_empty(),
            "{} runs no cargo",
            release.display()
        );
        outside.extend(
            subcommands
                .iter()
                .filter(|subcommand| !allowed.contains(&subcommand.as_str()))
                .map(|subcommand| format!("{}: cargo {subcommand}", release.display())),
        );
    }
    assert!(checked > 0, "no release sample recorded");
    assert!(
        outside.is_empty(),
        "cargo subcommands outside ReleaseCargo::ALL: {outside:#?}"
    );
    Ok(())
}
