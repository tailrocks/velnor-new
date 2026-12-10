// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

fn rendered_spec() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../generator/samples/skip-push-after-merge-group/expected/.github/workflows/ci.yml",
    );
    let workflow = fs::read_to_string(&path).unwrap_or_else(|e| unreachable!("{path:?}: {e}"));
    workflow
        .lines()
        .find_map(|line| line.trim().strip_prefix("GATE_SPEC: '"))
        .unwrap_or_else(|| unreachable!("the sample has no gate spec"))
        .trim_end_matches('\'')
        .replace("''", "'")
}

fn lane(result: &str) -> Value {
    json!({
        "result": result,
        "outputs": {"tests_run": "7", "tests_listed": "7", "tests_by_package": "pkg=7/7"}
    })
}

fn needs(lookup: &str, plan: &str, root: &str) -> String {
    json!({
        "rust-merge-group": {"result": lookup, "outputs": {"skip_push": ""}},
        "rust-plan": {"result": plan, "outputs": {
            "rust_root_mode": "some", "rust_root_tests": "run",
            "rust_xtask_mode": "some", "rust_xtask_tests": "run"
        }},
        "rust-root": lane(root),
        "rust-xtask": lane("success"),
    })
    .to_string()
}

fn gate(event: &str, needs: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["gate", "--spec-env", "GATE_SPEC"])
        .env("GATE_SPEC", rendered_spec())
        .env("NEEDS_JSON", needs)
        .env("GITHUB_EVENT_NAME", event)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"))
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn the_rendered_spec_names_the_lookup_job_for_a_push_to_the_default_branch() {
    assert!(
        rendered_spec().contains("--job rust-merge-group=default-branch-push"),
        "{}",
        rendered_spec()
    );
}

#[test]
fn a_skipped_lookup_on_a_pull_request_and_a_green_run_pass() {
    let output = gate("pull_request", &needs("skipped", "success", "success"));
    assert!(output.status.success(), "{}", text(&output));
    let output = gate("push", &needs("success", "success", "success"));
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn a_failed_cancelled_or_skipped_lane_fails_the_rendered_gate_with_the_lookup_skipped() {
    for result in ["failure", "cancelled", "skipped"] {
        let output = gate("pull_request", &needs("skipped", "success", result));
        assert_eq!(output.status.code(), Some(1), "{result}: {}", text(&output));
        assert!(
            text(&output).contains("rust-root"),
            "{result}: {}",
            text(&output)
        );
    }
}

#[test]
fn a_failed_plan_job_fails_the_rendered_gate() {
    let output = gate("pull_request", &needs("skipped", "failure", "skipped"));
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains("did not succeed"),
        "{}",
        text(&output)
    );
}

#[test]
fn a_lookup_that_failed_on_a_push_fails_the_rendered_gate() {
    let output = gate("push", &needs("failure", "success", "success"));
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains("rust-merge-group"),
        "{}",
        text(&output)
    );
}
