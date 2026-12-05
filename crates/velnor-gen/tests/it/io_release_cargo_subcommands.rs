// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::Value;
use velnor_release::ReleaseCargo;

use crate::facts::TestResult;
use crate::golden::{sample_dirs, samples};

fn is_cargo(token: &str) -> bool {
    token == "cargo"
        || token.ends_with("/cargo")
        || token
            .strip_prefix('$')
            .is_some_and(|name| name.trim_matches(['{', '}']) == "CARGO")
}

fn cargo_subcommands(script: &str) -> Vec<&str> {
    let tokens: Vec<&str> = script
        .split(|character: char| {
            character.is_whitespace()
                || matches!(
                    character,
                    ';' | '|' | '&' | '(' | ')' | '<' | '>' | '\'' | '"' | '`' | '\\'
                )
        })
        .filter(|token| !token.is_empty())
        .collect();
    tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| is_cargo(token))
        .map(|(at, _)| {
            tokens[at + 1..]
                .iter()
                .find(|token| !token.starts_with('+'))
                .copied()
                .unwrap_or_default()
        })
        .collect()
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
fn the_scan_finds_the_cargo_subcommand_in_every_way_a_step_can_name_cargo() {
    let cases: [(&str, &[&str]); 10] = [
        ("cargo build --release --locked", &["build"]),
        ("cargo +nightly nextest run", &["nextest"]),
        (
            "mise exec 'zig@0.17.1' 'aqua:rust-cross/cargo-zigbuild@0.24.1' -- cargo zigbuild --release",
            &["zigbuild"],
        ),
        ("$CARGO nextest run", &["nextest"]),
        ("\"${CARGO}\" nextest run", &["nextest"]),
        ("/usr/bin/cargo nextest run", &["nextest"]),
        ("cargo \\\n  nextest run", &["nextest"]),
        (
            "set -e\ncargo build && (cargo nextest run)",
            &["build", "nextest"],
        ),
        ("cargo", &[""]),
        (
            "mise install 'aqua:rust-cross/cargo-zigbuild@0.24.1'\necho \"$CARGO_HOME\"",
            &[],
        ),
    ];
    for (script, expected) in cases {
        assert_eq!(cargo_subcommands(script), expected, "{script}");
    }
}

#[test]
fn every_release_sample_runs_only_cargo_subcommands_the_release_cargo_list_names() -> TestResult {
    let allowed: Vec<&str> = ReleaseCargo::ALL
        .iter()
        .map(|cargo| cargo.subcommand())
        .collect();
    let mut invocations = 0;
    let mut outside = Vec::new();
    for sample in sample_dirs(&samples())? {
        let release = sample.join("expected/.github/workflows/release.yml");
        if !release.is_file() {
            continue;
        }
        let workflow: Value = serde_saphyr::from_str(&fs::read_to_string(&release)?)?;
        for script in run_steps(&workflow) {
            for subcommand in cargo_subcommands(script) {
                invocations += 1;
                if !allowed.contains(&subcommand) {
                    outside.push(format!("{}: cargo {subcommand}", release.display()));
                }
            }
        }
    }
    assert!(invocations > 0, "no release sample runs cargo");
    assert!(
        outside.is_empty(),
        "cargo subcommands outside ReleaseCargo::ALL: {outside:#?}"
    );
    Ok(())
}
