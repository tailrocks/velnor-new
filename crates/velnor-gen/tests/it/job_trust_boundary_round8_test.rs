// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::io::TestResult;
use crate::job_trust_boundary::violations;

/// A job that runs repository code and then reads `step`, beside a job `mint` whose steps mint a credential and
/// a step `m` of its own job that does too (`plain` is a step that publishes nothing).
fn after_repository_code(step: &Value, minting: bool) -> String {
    let mint = json!({"id": "mint", "name": "mint", "run": if minting { "velnor-ci app-token --owner=acme" } else { "echo ready" }});
    let build = json!({"name": "build", "run": "make test"});
    json!({"jobs": {
        "mint": {"outputs": {"app_token": "${{ steps.mint.outputs.token }}", "private-token": "${{ steps.mint.outputs.token }}", "version": "1"}, "steps": [mint.clone()]},
        "j": {"needs": "mint", "steps": [mint, build, step]},
    }})
    .to_string()
}

#[test]
fn a_token_reached_through_step_or_needs_outputs_is_a_token() -> TestResult {
    for (name, value, line) in [
        ("GIT_TOKEN", "${{ steps.mint.outputs.token }}", "j: \"publish\" carries a token"),
        ("VELNOR_PRIVATE_TOKEN", "${{ steps.private-token-rust.outputs.token }}", "j: \"publish\" carries a token"),
        ("CREDENTIAL", "${{ needs.mint.outputs.app_token }}", "j: reads a credential-bearing output of mint and runs repository code"),
        ("CREDENTIAL", "${{ needs.mint.outputs.private-token }}", "j: reads a credential-bearing output of mint and runs repository code"),
        ("CREDENTIAL", "${{ format('{0}', steps.Mint.outputs.Token) }}", "j: \"publish\" carries a token"),
    ] {
        let step = json!({"name": "publish", "env": {name: value}, "run": "true"});
        assert_eq!(violations(&after_repository_code(&step, true))?, vec![line.to_owned()], "{name}={value}");
    }
    Ok(())
}

#[test]
fn an_output_that_is_not_a_credential_is_not_a_token() -> TestResult {
    for (value, minting) in [("${{ steps.mint.outputs.version }}", false), ("${{ needs.mint.outputs.version }}", false)] {
        let step = json!({"name": "publish", "env": {"VERSION": value}, "run": "true"});
        assert_eq!(violations(&after_repository_code(&step, minting))?, Vec::<String>::new(), "{value}");
    }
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
        assert_eq!(
            crate::job_trust_boundary_credential::write_job_violations(&workflow)?,
            vec![format!("call: reusable workflow {}", crate::job_trust_boundary_credential::WRITE_VIOLATION)],
            "permissions {permissions}"
        );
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
