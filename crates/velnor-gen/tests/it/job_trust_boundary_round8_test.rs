// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::io::TestResult;
use crate::job_trust_boundary::{secret_job_violations, violations};

fn after_repository_code(step: &Value) -> String {
    let build = json!({"name": "build", "run": "make test"});
    json!({"jobs": {"j": {"steps": [build, step]}}}).to_string()
}

#[test]
fn image_and_tools_verdict_commands_after_repository_code_are_a_violation() -> TestResult {
    for run in [
        ". \"$VELNOR_EXEC\" image verify --dir dist --sums \"$SUMS\"",
        ". \"$VELNOR_EXEC\" image gate --repo=\"$REPOSITORY\" --sha=\"$COMMIT\" --only=tip",
        ". \"$VELNOR_EXEC\" tools-verify check",
    ] {
        let workflow = after_repository_code(&json!({"name": "verdict", "run": run}));
        assert_eq!(violations(&workflow)?, vec!["j: \"verdict\" produces a verdict".to_owned()], "{run}");
    }
    Ok(())
}

#[test]
fn a_token_reached_through_step_or_needs_outputs_is_a_token() -> TestResult {
    for (name, value) in [
        ("GIT_TOKEN", "${{ steps.mint.outputs.token }}"),
        ("VELNOR_PRIVATE_TOKEN", "${{ steps.private-token-rust.outputs.token }}"),
        ("CREDENTIAL", "${{ needs.mint.outputs.app_token }}"),
        ("CREDENTIAL", "${{ needs.mint.outputs.private-token }}"),
        ("CREDENTIAL", "${{ format('{0}', steps.Mint.outputs.Token) }}"),
    ] {
        let step = json!({"name": "publish", "env": {name: value}, "run": "true"});
        assert_eq!(violations(&after_repository_code(&step))?, vec!["j: \"publish\" carries a token".to_owned()], "{name}={value}");
    }
    Ok(())
}

#[test]
fn an_output_that_is_not_a_token_is_not_a_token() -> TestResult {
    let step = json!({"name": "publish", "env": {"VERSION": "${{ steps.mint.outputs.version }}"}, "run": "true"});
    assert_eq!(violations(&after_repository_code(&step))?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_local_reusable_call_is_repository_code_with_the_callers_grants() -> TestResult {
    for permissions in [
        json!({"contents": "write"}),
        json!({"contents": "write", "packages": "write", "pull-requests": "write"}),
        Value::Null,
    ] {
        let mut job = json!({"uses": "./.github/workflows/handwritten.yml"});
        if !permissions.is_null() {
            job["permissions"] = permissions.clone();
        }
        let workflow = json!({"on": "push", "jobs": {"call": job}}).to_string();
        let found = violations(&workflow)?.len() + secret_job_violations(&workflow)?.len();
        assert!(found > 0, "no violation for permissions {permissions}");
    }
    Ok(())
}

#[test]
fn a_local_reusable_call_with_read_only_grants_is_not_flagged() -> TestResult {
    let job = json!({"uses": "./.github/workflows/handwritten.yml", "permissions": {"contents": "read"}});
    let workflow = json!({"on": "push", "jobs": {"call": job}}).to_string();
    assert_eq!(violations(&workflow)?, Vec::<String>::new());
    Ok(())
}
