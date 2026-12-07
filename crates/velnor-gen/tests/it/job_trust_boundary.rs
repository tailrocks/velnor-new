// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use velnor_model::PRIVATE_HANDOFF_HELPER;

use crate::facts::TestResult;
use crate::golden::{load, sample_dirs, samples};
use crate::job_trust_boundary_fetch::fetch_with_the_signing_key;
use crate::release_plz_run::{refused_configs, release_plz_configs};

const SECRET_VALUE: &str = "secrets.";
const SECRET_MARKERS: &[&str] = &[
    "GITHUB_TOKEN",
    "GH_TOKEN",
    "github.token",
    "ACTIONS_RUNTIME_TOKEN",
    SECRET_VALUE,
];
const PROVENANCE_SCOPES: &[&str] = &["id-token", "attestations"];
const PROVENANCE_VIOLATION: &str =
    "runs repository code in a job that holds id-token or attestations write";
const VERDICT_MARKERS: &[&str] = &[
    "velnor-ci verify",
    "velnor-ci gate",
    "velnor-ci cache check",
    "cache verify",
    "$VELNOR_EXEC\" gate ",
    "$VELNOR_EXEC\" cache check ",
];

fn text(value: &Value) -> String {
    value.to_string()
}

fn runs_repository_code(step: &Value) -> bool {
    let run = step["run"].as_str().unwrap_or_default();
    run.contains("$VELNOR_EXEC\" run ")
        || run.contains("cargo")
        || run.contains("mise run")
        || step["uses"].as_str().is_some_and(|u| u.starts_with("./"))
}

fn holds_provenance_write(job: &Value) -> bool {
    PROVENANCE_SCOPES
        .iter()
        .any(|scope| job["permissions"][scope] == "write")
}

fn in_another_directory(step: &Value, job: &Value, workflow: &Value) -> bool {
    !step["working-directory"].is_null()
        || !job["defaults"]["run"]["working-directory"].is_null()
        || !workflow["defaults"]["run"]["working-directory"].is_null()
}

fn runs_unrefused_release_plz(step: &Value, refused: &[(String, Value)], moved: bool) -> bool {
    release_plz_configs(step["run"].as_str().unwrap_or_default())
        .iter()
        .any(|config| {
            moved
                || config.as_ref().is_none_or(|path| {
                    !refused.iter().any(|(refused_path, condition)| {
                        refused_path == path && (condition.is_null() || *condition == step["if"])
                    })
                })
        })
}

fn needs_a_clean_job(step: &Value, inherited: &str) -> Option<&'static str> {
    let own = text(step);
    if SECRET_MARKERS
        .iter()
        .any(|m| own.contains(m) || inherited.contains(m))
    {
        return Some("carries a token");
    }
    let run = step["run"].as_str().unwrap_or_default();
    if VERDICT_MARKERS.iter().any(|m| run.contains(m)) {
        return Some("produces a verdict");
    }
    None
}

fn steps_with_code<'a>(job: &'a Value, workflow: &Value) -> Vec<(&'a Value, bool)> {
    let mut refused: Vec<(String, Value)> = Vec::new();
    let mut steps = Vec::new();
    for step in job["steps"].as_array().map_or(&[][..], Vec::as_slice) {
        let moved = in_another_directory(step, job, workflow);
        steps.push((
            step,
            runs_repository_code(step)
                || runs_unrefused_release_plz(step, &refused, moved)
                || fetch_with_the_signing_key(job, step),
        ));
        if !moved && step["continue-on-error"].is_null() {
            let condition = step["if"].clone();
            refused.extend(
                refused_configs(step["run"].as_str().unwrap_or_default())
                    .into_iter()
                    .map(|path| (path, condition.clone())),
            );
        }
    }
    steps
}

pub(crate) fn violations(workflow: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let parsed: Value = crate::yaml_tree::document(workflow)?;
    let mut found = Vec::new();
    let workflow_env = text(&parsed["env"]);
    for (id, job) in parsed["jobs"].as_object().ok_or("jobs")? {
        let inherited = format!("{workflow_env}{}", text(&job["env"]));
        let provenance = holds_provenance_write(job);
        let mut executed = false;
        for (step, runs_code) in steps_with_code(job, &parsed) {
            if (executed || runs_code)
                && let Some(why) = needs_a_clean_job(step, &inherited)
            {
                found.push(format!("{id}: {} {why}", step["name"]));
            }
            if provenance && runs_code {
                found.push(format!("{id}: {} {PROVENANCE_VIOLATION}", step["name"]));
            }
            executed |= runs_code;
        }
    }
    Ok(found)
}

pub(crate) fn secret_job_violations(
    workflow: &str,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let parsed: Value = crate::yaml_tree::document(workflow)?;
    let mut found = Vec::new();
    let workflow_env = text(&parsed["env"]);
    for (id, job) in parsed["jobs"].as_object().ok_or("jobs")? {
        if !format!("{workflow_env}{}", text(job)).contains(SECRET_VALUE) {
            continue;
        }
        for (step, runs_code) in steps_with_code(job, &parsed) {
            if runs_code {
                found.push(format!(
                    "{id}: references a secret and runs repository code in {}",
                    step["name"]
                ));
            }
        }
    }
    Ok(found)
}

#[test]
fn no_token_or_verdict_step_follows_repository_code_in_the_same_job() -> TestResult {
    let mut all = Vec::new();
    for dir in sample_dirs(&samples())? {
        let workflows = dir.join("expected/.github/workflows");
        let Ok(entries) = fs::read_dir(&workflows) else {
            continue;
        };
        for entry in entries {
            let path = entry?.path();
            for found in violations(&fs::read_to_string(&path)?)? {
                all.push(format!("{}: {found}", path.display()));
            }
        }
    }
    assert!(all.is_empty(), "{}", all.join("\n"));
    Ok(())
}

fn samples_at_the_handoff_pin() -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let mut at_the_pin = Vec::new();
    for dir in sample_dirs(&samples())? {
        let facts = velnor_rust::detect(&load(&dir)?)?;
        if facts
            .helper
            .is_some_and(|helper| helper.version().at_least(PRIVATE_HANDOFF_HELPER))
        {
            at_the_pin.push(dir);
        }
    }
    Ok(at_the_pin)
}

#[test]
fn no_job_that_references_a_secret_runs_repository_code() -> TestResult {
    let at_the_pin = samples_at_the_handoff_pin()?;
    assert!(
        at_the_pin.iter().any(|dir| dir.ends_with("image-private-handoff")),
        "{at_the_pin:?}"
    );
    let mut all = Vec::new();
    for dir in at_the_pin {
        let workflows = dir.join("expected/.github/workflows");
        let Ok(entries) = fs::read_dir(&workflows) else {
            continue;
        };
        for entry in entries {
            let path = entry?.path();
            for found in secret_job_violations(&fs::read_to_string(&path)?)? {
                all.push(format!("{}: {found}", path.display()));
            }
        }
    }
    assert!(all.is_empty(), "{}", all.join("\n"));
    Ok(())
}

#[test]
fn a_secret_step_before_a_cargo_step_is_a_violation() -> TestResult {
    let workflow = "jobs:\n  j:\n    steps:\n      - name: mint\n        env:\n          KEY: ${{ secrets.KEY }}\n        run: echo\n      - name: build\n        run: cargo build\n";
    assert_eq!(
        secret_job_violations(workflow)?,
        vec!["j: references a secret and runs repository code in \"build\"".to_owned()]
    );
    Ok(())
}

#[test]
fn a_token_step_after_a_cargo_step_is_a_violation() -> TestResult {
    let workflow = "jobs:\n  j:\n    steps:\n      - name: build\n        run: cargo build\n      - name: publish\n        env:\n          GITHUB_TOKEN: ${{ github.token }}\n        run: echo\n";
    assert_eq!(
        violations(workflow)?,
        vec!["j: \"publish\" carries a token".to_owned()]
    );
    Ok(())
}

#[test]
fn a_step_that_runs_repository_code_and_carries_a_token_is_a_violation() -> TestResult {
    let workflow = "jobs:\n  j:\n    steps:\n      - name: build\n        env:\n          GITHUB_TOKEN: ${{ github.token }}\n        run: cargo build\n";
    assert_eq!(
        violations(workflow)?,
        vec!["j: \"build\" carries a token".to_owned()]
    );
    Ok(())
}

#[test]
fn a_token_in_the_workflow_or_job_environment_reaches_every_step() -> TestResult {
    let steps =
        "      - name: build\n        run: cargo build\n      - name: after\n        run: echo\n";
    let expected = vec![
        "j: \"build\" carries a token".to_owned(),
        "j: \"after\" carries a token".to_owned(),
    ];
    let workflow_level =
        format!("env:\n  GH_TOKEN: ${{{{ github.token }}}}\njobs:\n  j:\n    steps:\n{steps}");
    let job_level = format!(
        "jobs:\n  j:\n    env:\n      GITHUB_TOKEN: ${{{{ github.token }}}}\n    steps:\n{steps}"
    );
    assert_eq!(violations(&workflow_level)?, expected);
    assert_eq!(violations(&job_level)?, expected);
    Ok(())
}

#[test]
fn the_generated_gate_and_cache_check_commands_are_verdicts() -> TestResult {
    let workflow = "jobs:\n  j:\n    steps:\n      - name: build\n        run: cargo build\n      - name: gate\n        run: '. \"$VELNOR_EXEC\" gate --spec-env GATE_SPEC'\n      - name: check\n        run: '. \"$VELNOR_EXEC\" cache check --success \"$CACHE_OK\"'\n";
    assert_eq!(
        violations(workflow)?,
        vec![
            "j: \"gate\" produces a verdict".to_owned(),
            "j: \"check\" produces a verdict".to_owned()
        ]
    );
    Ok(())
}

#[test]
fn a_verdict_step_injected_after_the_tests_of_a_generated_workflow_is_a_violation() -> TestResult {
    let path = samples().join("two-roots/expected/.github/workflows/ci.yml");
    let marker = "      - name: Upload cache metrics\n";
    let injected = fs::read_to_string(path)?.replacen(
        marker,
        &format!("      - name: Verify\n        run: '. \"$VELNOR_EXEC\" cache verify'\n{marker}"),
        1,
    );
    assert_eq!(
        violations(&injected)?,
        vec!["rust-root: \"Verify\" produces a verdict".to_owned()]
    );
    Ok(())
}

#[test]
fn a_job_that_holds_provenance_write_and_runs_repository_code_is_a_violation() -> TestResult {
    for scope in PROVENANCE_SCOPES {
        let workflow = format!(
            "jobs:\n  j:\n    permissions:\n      {scope}: write\n    steps:\n      - name: build\n        run: cargo build\n      - name: after\n        run: echo\n"
        );
        assert_eq!(
            violations(&workflow)?,
            vec![format!("j: \"build\" {PROVENANCE_VIOLATION}")]
        );
    }
    let read_only = "jobs:\n  j:\n    permissions:\n      id-token: read\n      contents: read\n    steps:\n      - name: build\n        run: cargo build\n";
    assert_eq!(violations(read_only)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_build_step_injected_into_a_generated_attest_job_is_a_violation() -> TestResult {
    let path = samples().join("release-bin-attest/expected/.github/workflows/release.yml");
    let marker = "      - name: Write SHA256SUMS\n";
    let injected = fs::read_to_string(path)?.replacen(
        marker,
        &format!("      - name: Build\n        run: cargo build\n{marker}"),
        1,
    );
    assert_eq!(
        violations(&injected)?,
        vec![format!("sums-app: \"Build\" {PROVENANCE_VIOLATION}")]
    );
    Ok(())
}

