// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::Value;
use velnor_gen::expected_traced;

use crate::facts::TestResult;
use crate::golden::{load, sample_dirs, samples};
use crate::release_token_detector::offence;
use crate::release_token_pin::Trusted;

const SETUP_VELNOR: &str = "tailrocks/velnor-new/actions/setup-velnor";
const NEVER_LOAD_REPOSITORY_CONFIG: [&str; 11] = [
    SETUP_VELNOR,
    "docker/login-action",
    "docker/setup-buildx-action",
    "actions/attest-build-provenance",
    "jdx/mr-boxington-action",
    "actions/create-github-app-token",
    "actions/cache/restore",
    "actions/cache/save",
    "actions/upload-artifact",
    "actions/download-artifact",
    "actions/checkout",
];

pub(crate) fn uses_offence(step: &Value) -> Option<&'static str> {
    let uses = step["uses"].as_str()?;
    let action = uses.split('@').next().unwrap_or_default();
    if !NEVER_LOAD_REPOSITORY_CONFIG.contains(&action) {
        return Some("an action that may load repository config");
    }
    (action == "actions/checkout" && step["with"]["persist-credentials"] != false)
        .then_some("a checkout that keeps credentials")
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
                if let Some(found) = uses_offence(step) {
                    offences.insert(format!("{path:?} {job}: {found}: {}", step["uses"]));
                }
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
fn the_uses_rule_names_each_kind_of_step() {
    let step = |uses: &str, with: Value| serde_json::json!({"uses": uses, "with": with});
    let checkout = |keep: Value| step("actions/checkout@abc", serde_json::json!({"persist-credentials": keep}));
    assert_eq!(uses_offence(&checkout(false.into())), None);
    assert_eq!(uses_offence(&checkout(true.into())), Some("a checkout that keeps credentials"));
    assert_eq!(uses_offence(&step("actions/checkout@abc", Value::Null)), Some("a checkout that keeps credentials"));
    for action in [SETUP_VELNOR, "actions/cache/save", "actions/cache/restore", "actions/upload-artifact", "actions/download-artifact", "actions/create-github-app-token", "docker/login-action", "docker/setup-buildx-action", "actions/attest-build-provenance", "jdx/mr-boxington-action"] {
        assert_eq!(uses_offence(&step(&format!("{action}@abc"), Value::Null)), None, "{action}");
    }
    for action in ["jdx/mise-action", "docker/build-push-action", "actions/github-script", "./local"] {
        assert!(uses_offence(&step(&format!("{action}@abc"), Value::Null)).is_some(), "{action}");
    }
    assert_eq!(uses_offence(&serde_json::json!({"run": "true"})), None);
}
