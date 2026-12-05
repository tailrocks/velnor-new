// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::Value;

use crate::facts::TestResult;
use crate::golden::{sample_dirs, samples};

const SECRET_MARKERS: &[&str] = &[
    "GITHUB_TOKEN",
    "GH_TOKEN",
    "github.token",
    "ACTIONS_RUNTIME_TOKEN",
    "secrets.",
];
const VERDICT_MARKERS: &[&str] = &[
    "velnor-ci verify",
    "velnor-ci gate",
    "velnor-ci cache check",
    "cache verify",
    "$VELNOR_EXEC\" gate ",
    "$VELNOR_EXEC\" cache check ",
];

const CONFIG_REFUSAL: &str = "velnor-ci release check-config";
const RELEASE_PLZ: &str = "release-plz";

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

fn runs_release_plz(step: &Value) -> bool {
    step["run"]
        .as_str()
        .and_then(|run| run.split_whitespace().next())
        .is_some_and(|program| program.trim_matches('"').rsplit('/').next() == Some(RELEASE_PLZ))
}

fn refuses_release_plz_configs(step: &Value) -> bool {
    step["run"]
        .as_str()
        .is_some_and(|run| run.starts_with(CONFIG_REFUSAL))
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

pub(crate) fn violations(workflow: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let parsed: Value = crate::yaml_tree::document(workflow)?;
    let mut found = Vec::new();
    let workflow_env = text(&parsed["env"]);
    for (id, job) in parsed["jobs"].as_object().ok_or("jobs")? {
        let inherited = format!("{workflow_env}{}", text(&job["env"]));
        let mut executed = false;
        let mut refused = false;
        for step in job["steps"].as_array().map_or(&[][..], Vec::as_slice) {
            let runs_code = runs_repository_code(step) || (runs_release_plz(step) && !refused);
            if (executed || runs_code)
                && let Some(why) = needs_a_clean_job(step, &inherited)
            {
                found.push(format!("{id}: {} {why}", step["name"]));
            }
            executed |= runs_code;
            refused |= refuses_release_plz_configs(step);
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

const REFUSAL_STEP: &str =
    "      - name: refuse\n        run: velnor-ci release check-config release-plz.toml\n";
const RELEASE_PLZ_STEP: &str = "      - name: tag\n        env:\n          GITHUB_TOKEN: ${{ steps.app.outputs.token }}\n        run: '\"$RUNNER_TEMP/release-plz\" release --forge github'\n";

#[test]
fn release_plz_holding_a_token_without_the_config_refusal_before_it_is_a_violation() -> TestResult {
    let workflow = format!("jobs:\n  j:\n    steps:\n{RELEASE_PLZ_STEP}");
    assert_eq!(
        violations(&workflow)?,
        vec!["j: \"tag\" carries a token".to_owned()]
    );
    Ok(())
}

#[test]
fn a_config_refusal_after_release_plz_does_not_guard_it() -> TestResult {
    let workflow = format!("jobs:\n  j:\n    steps:\n{RELEASE_PLZ_STEP}{REFUSAL_STEP}");
    assert_eq!(
        violations(&workflow)?,
        vec!["j: \"tag\" carries a token".to_owned()]
    );
    Ok(())
}

#[test]
fn release_plz_after_the_config_refusal_is_not_repository_code() -> TestResult {
    let after = "      - name: record\n        env:\n          GITHUB_TOKEN: ${{ github.token }}\n        run: velnor-ci release record\n";
    let workflow = format!("jobs:\n  j:\n    steps:\n{REFUSAL_STEP}{RELEASE_PLZ_STEP}{after}");
    assert_eq!(violations(&workflow)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn unpacking_the_release_plz_archive_is_not_a_release_plz_run() -> TestResult {
    let workflow = "jobs:\n  j:\n    steps:\n      - name: unpack\n        run: 'tar --extract --file \"$RUNNER_TEMP/release-plz.tar.gz\" release-plz'\n      - name: after\n        env:\n          GITHUB_TOKEN: ${{ github.token }}\n        run: echo\n";
    assert_eq!(violations(workflow)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_generated_release_workflow_without_its_config_refusal_hands_the_app_token_to_release_plz()
-> TestResult {
    let path = samples().join("release-bin/expected/.github/workflows/release.yml");
    let original = fs::read_to_string(path)?;
    assert_eq!(violations(&original)?, Vec::<String>::new());
    let unguarded = original.replace(
        "velnor-ci release check-config",
        "velnor-ci release preflight",
    );
    let found = violations(&unguarded)?;
    for step in [
        "release-pr: \"Open the release pull request of the repository root\" carries a token",
        "tag: \"Tag the releases of the repository root\" carries a token",
    ] {
        assert!(found.iter().any(|line| line == step), "{step}: {found:?}");
    }
    Ok(())
}
