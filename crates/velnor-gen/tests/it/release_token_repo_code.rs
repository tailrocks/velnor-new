// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use velnor_gen::expected_traced;

use crate::facts::TestResult;
use crate::golden::{load, sample_dirs, samples};
use crate::release_token_pin::Trusted;

const SEPARATORS: [&str; 5] = ["&&", "||", ";", "|", "\n"];
const SHELLS: [&str; 3] = ["bash", "sh", "zsh"];

fn segments(run: &str) -> Vec<String> {
    SEPARATORS
        .iter()
        .fold(vec![run.to_owned()], |parts, separator| {
            parts
                .iter()
                .flat_map(|part| part.split(separator).map(str::to_owned).collect::<Vec<_>>())
                .collect()
        })
}

fn runs_repository_code(segment: &str) -> Option<&'static str> {
    let words: Vec<&str> = segment
        .split_whitespace()
        .map(|word| word.trim_matches(['\'', '"']))
        .collect();
    let program = words.iter().find(|word| !word.contains('=') && **word != "env")?;
    if program.starts_with("./") || program.starts_with("../") {
        return Some("a path program");
    }
    if words.iter().any(|word| *word == "cargo" || word.ends_with("/cargo")) {
        return Some("cargo");
    }
    if SHELLS.contains(program) && words.iter().any(|word| Path::new(word).extension().is_some_and(|extension| extension == "sh")) {
        return Some("a repository script");
    }
    None
}

pub(crate) fn offence(run: &str, checks: &BTreeSet<String>) -> Option<&'static str> {
    if checks.contains(run) {
        return Some("a release check");
    }
    segments(run).iter().find_map(|segment| runs_repository_code(segment))
}

fn check_runs(sample: &Path) -> BTreeSet<String> {
    fs::read_to_string(sample.join("view/.velnor/release.toml"))
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|table| table.get("checks").and_then(|checks| checks.as_array().cloned()))
        .into_iter()
        .flatten()
        .filter_map(|check| check.get("run")?.as_str().map(str::to_owned))
        .collect()
}

#[test]
fn no_generated_step_of_any_sample_runs_repository_code() -> TestResult {
    let mut checked = 0;
    let mut with_checks = 0;
    let mut offences = BTreeSet::new();
    for sample in sample_dirs(&samples())? {
        let checks = check_runs(&sample);
        with_checks += usize::from(!checks.is_empty());
        for (path, manifest) in &expected_traced(&load(&sample)?)?.trusted {
            for (job, step) in Trusted::parse(manifest)?.generated_steps() {
                let Some(run) = step["run"].as_str() else { continue };
                checked += 1;
                if let Some(found) = offence(run, &checks) {
                    let run: String = run.chars().take(70).collect();
                    offences.insert(format!("{path:?} {job}: {found}: {run}"));
                }
            }
        }
    }
    assert_eq!(offences, BTreeSet::new());
    assert!(checked >= 500, "{checked}");
    assert!(with_checks >= 1, "{with_checks}");
    Ok(())
}

#[test]
fn the_detector_names_each_kind_of_repository_code() {
    let checks = BTreeSet::from(["bash scripts/check.sh".to_owned()]);
    for (run, kind) in [
        ("./app --version", "a path program"),
        ("cd x && ./app check-tag \"$TAG\"", "a path program"),
        ("velnor-ci run -- cargo build", "cargo"),
        ("mise exec rust -- cargo fetch", "cargo"),
        ("bash tools/build.sh", "a repository script"),
        ("bash scripts/check.sh", "a release check"),
    ] {
        assert_eq!(offence(run, &checks), Some(kind), "{run}");
    }
    for run in ["mkdir -p dist", "gh release create v1", "rustup target add x", "velnor-ci release record"] {
        assert_eq!(offence(run, &checks), None, "{run}");
    }
}
