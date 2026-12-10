// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::{Command, Output};

use crate::support::fresh_dir;

const SPEC: &str =
    "--plan rust-plan --job rust-plan=always --job rust-test=lane:root --tests rust-test=root";
const WORKFLOW_SPEC: &str = "--plan rust-plan --job rust-plan=always --job rust=lane:root --job rust-lane-local-mode=lane:root --job policy=policy+not-merge-group-passed --job lint-jactionlint=not-merge-group-passed --job lint-alint=not-merge-group-passed --job lint-generator-samples=lint:generator_samples+not-merge-group-passed --job lint-hosted-phase-measurement=lint:hosted_phase_measurement+not-merge-group-passed --job lint-mise-binary-digests=lint:mise_binary_digests+not-merge-group-passed --job lint-validate-hk=lint:validate_hk+not-merge-group-passed --job lint-generated-check=lint:generated_check --tests rust=root --tests rust-lane-local-mode=root";

fn canonical(text: &str) -> bool {
    !(text.is_empty() || text.len() > 1 && text.starts_with('0'))
        && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn needs(plan_result: &str, test_result: &str, tests_run: &str, listed: &str) -> String {
    let packages = if canonical(tests_run) && canonical(listed) {
        format!(r#","tests_by_package":"pkg={tests_run}/{listed}""#)
    } else {
        String::new()
    };
    format!(
        r#"{{"rust-plan":{{"result":"{plan_result}","outputs":{{"rust_root_mode":"some","rust_root_tests":"run"}}}},"rust-test":{{"result":"{test_result}","outputs":{{"tests_run":"{tests_run}","tests_listed":"{listed}"{packages}}}}}}}"#
    )
}

fn gate(label: &str, needs: Option<&str>) -> (Output, String) {
    gate_with(label, SPEC, needs)
}

fn gate_with(label: &str, spec: &str, needs: Option<&str>) -> (Output, String) {
    gate_with_event(label, spec, needs, "pull_request")
}

fn gate_with_event(label: &str, spec: &str, needs: Option<&str>, event: &str) -> (Output, String) {
    let dir = fresh_dir("velnor-ci-gate", label);
    let summary = dir.join("summary");
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .args(["gate", "--spec-env", "GATE_SPEC"])
        .env("GATE_SPEC", spec)
        .env_remove("NEEDS_JSON")
        .env("GITHUB_EVENT_NAME", event)
        .env("GITHUB_STEP_SUMMARY", &summary);
    if let Some(needs) = needs {
        command.env("NEEDS_JSON", needs);
    }
    let output = command.output().unwrap_or_else(|e| unreachable!("{e}"));
    (output, fs::read_to_string(&summary).unwrap_or_default())
}

#[test]
fn a_green_plan_with_tests_exits_0_and_writes_the_table_to_the_step_summary() {
    let (output, summary) = gate("green", Some(&needs("success", "success", "7", "7")));
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout, summary);
    assert!(stdout.contains("**Required: pass**"), "{stdout}");
    assert!(
        stdout.contains("| rust-test | scheduled | success |"),
        "{stdout}"
    );
}

#[test]
fn every_fail_closed_case_exits_1_and_names_the_reason() {
    let cases = [
        (
            "plan-failed",
            needs("failure", "skipped", "", ""),
            "did not succeed",
        ),
        (
            "cancelled",
            needs("success", "cancelled", "7", "7"),
            "result is cancelled",
        ),
        (
            "skipped",
            needs("success", "skipped", "", ""),
            "result is skipped",
        ),
        (
            "zero",
            needs("success", "success", "0", "3"),
            "package pkg of root listed 3 tests and ran none",
        ),
        (
            "no-listed",
            needs("success", "success", "7", ""),
            "tests_by_package is missing or malformed",
        ),
        (
            "empty",
            needs("success", "success", "", ""),
            "tests_by_package is missing or malformed",
        ),
        (
            "not-json",
            "not json".to_owned(),
            "NEEDS_JSON is not the needs context",
        ),
        (
            "not-an-object",
            "[]".to_owned(),
            "NEEDS_JSON is not the needs context",
        ),
        (
            "empty-object",
            "{}".to_owned(),
            "the plan job rust-plan is not in needs",
        ),
    ];
    for (label, needs, reason) in cases {
        let (output, summary) = gate(label, Some(&needs));
        assert_eq!(output.status.code(), Some(1), "{label}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(reason), "{label}: {stderr}");
        assert!(summary.contains("**Required: FAIL**"), "{label}: {summary}");
    }
}

#[test]
fn a_shard_without_a_package_map_fails_even_while_another_shard_ran_some() {
    let spec = "--plan rust-plan --job rust-plan=always --job rust-test-a=lane:root --job rust-test-b=lane:root --tests rust-test-a=root --tests rust-test-b=root";
    let needs = r#"{"rust-plan":{"result":"success","outputs":{"rust_root_mode":"some","rust_root_tests":"run"}},"rust-test-a":{"result":"success","outputs":{"tests_run":"4","tests_listed":"4","tests_ignored":"0","tests_by_package":"pkg=4/4"}},"rust-test-b":{"result":"success","outputs":{"tests_run":"0","tests_listed":"0","tests_ignored":"0"}}}"#;
    let (output, summary) = gate_with("shard-empty", spec, Some(needs));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("tests_by_package is missing or malformed in a test job of root"),
        "{stderr}"
    );
    assert!(summary.contains("**Required: FAIL**"), "{summary}");
}

#[test]
fn a_shard_that_reports_the_empty_map_passes_while_another_shard_ran_some() {
    let spec = "--plan rust-plan --job rust-plan=always --job rust-test-a=lane:root --job rust-test-b=lane:root --tests rust-test-a=root --tests rust-test-b=root";
    let needs = r#"{"rust-plan":{"result":"success","outputs":{"rust_root_mode":"some","rust_root_tests":"run"}},"rust-test-a":{"result":"success","outputs":{"tests_run":"4","tests_listed":"4","tests_ignored":"0","tests_by_package":"pkg=4/4"}},"rust-test-b":{"result":"success","outputs":{"tests_run":"0","tests_listed":"0","tests_ignored":"0","tests_by_package":"{}"}}}"#;
    let (output, summary) = gate_with("shard-explicit-empty", spec, Some(needs));
    assert!(output.status.success(), "{output:?}");
    assert!(summary.contains("**Required: pass**"), "{summary}");
}

#[test]
fn a_lone_job_that_listed_and_ran_no_tests_fails_without_its_package_map() {
    let needs = r#"{"rust-plan":{"result":"success","outputs":{"rust_root_mode":"some","rust_root_tests":"run"}},"rust-test":{"result":"success","outputs":{"tests_run":"0","tests_listed":"0","tests_ignored":"0"}}}"#;
    let (output, summary) = gate("lone-empty", Some(needs));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("tests_by_package is missing or malformed in a test job of root"),
        "{stderr}"
    );
    assert!(summary.contains("**Required: FAIL**"), "{summary}");
}

#[test]
fn a_lone_job_that_reports_the_empty_map_fails_as_a_zero_test_lane() {
    let needs = r#"{"rust-plan":{"result":"success","outputs":{"rust_root_mode":"some","rust_root_tests":"run"}},"rust-test":{"result":"success","outputs":{"tests_run":"0","tests_listed":"0","tests_ignored":"0","tests_by_package":"{}"}}}"#;
    let (output, summary) = gate("lone-explicit-empty", Some(needs));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("a test job of root listed no tests and ran none"),
        "{stderr}"
    );
    assert!(summary.contains("**Required: FAIL**"), "{summary}");
}

#[test]
fn a_missing_needs_variable_fails() {
    let (output, _) = gate("no-needs", None);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("NEEDS_JSON is not set"));
}

#[test]
fn a_missing_or_malformed_spec_fails_before_anything_passes() {
    for spec in [
        None,
        Some(""),
        Some("--plan rust-plan --job rust-plan=sometimes"),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
        command
            .args(["gate", "--spec-env", "GATE_SPEC"])
            .env_remove("GATE_SPEC")
            .env("NEEDS_JSON", needs("success", "success", "7", "7"));
        if let Some(spec) = spec {
            command.env("GATE_SPEC", spec);
        }
        let output = command.output().unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(output.status.code(), Some(1), "{spec:?}: {output:?}");
    }
}

#[test]
fn the_workflow_spec_fails_a_skipped_planned_job_and_passes_an_unplanned_job() {
    let skipped_planned = r#"
        {
            "rust-plan": {
                "result": "success",
                "outputs": {
                    "skip_push": "false",
                    "rust_root_mode": "some",
                    "rust_root_tests": "run",
                    "rust_deny": "skip",
                    "rust_machete": "skip",
                    "lint_generator_samples": "skip",
                    "lint_hosted_phase_measurement": "skip",
                    "lint_mise_binary_digests": "skip",
                    "lint_validate_hk": "skip",
                    "lint_generated_check": "run"
                }
            },
            "rust": {
                "result": "success",
                "outputs": {
                    "tests_run": "1",
                    "tests_listed": "1",
                    "tests_by_package": "pkg=1/1"
                }
            },
            "rust-lane-local-mode": {
                "result": "success",
                "outputs": {
                    "tests_run": "1",
                    "tests_listed": "1",
                    "tests_by_package": "pkg=1/1"
                }
            },
            "policy": {"result": "success"},
            "lint-jactionlint": {"result": "success"},
            "lint-alint": {"result": "skipped"},
            "lint-generator-samples": {"result": "skipped"},
            "lint-hosted-phase-measurement": {"result": "skipped"},
            "lint-mise-binary-digests": {"result": "skipped"},
            "lint-validate-hk": {"result": "skipped"},
            "lint-generated-check": {"result": "success"}
        }
    "#;
    let (output, _) = gate_with(
        "workflow-planned-skipped",
        WORKFLOW_SPEC,
        Some(skipped_planned),
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("lint-alint"));

    let unplanned = skipped_planned.replace("\"skip_push\": \"false\"", "\"skip_push\": \"true\"");
    assert_ne!(
        unplanned, skipped_planned,
        "the skip_push replacement must change the fixture"
    );
    let (output, _) = gate_with_event(
        "workflow-unplanned-skipped",
        WORKFLOW_SPEC,
        Some(&unplanned),
        "push",
    );
    assert!(output.status.success(), "{output:?}");
}
