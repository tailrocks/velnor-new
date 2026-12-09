// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::io::TestResult;
use crate::job_trust_boundary::violations;

fn after_repository_code(step: &Value) -> String {
    let build = json!({"name": "build", "run": "make test"});
    json!({"jobs": {"j": {"steps": [build, step]}}}).to_string()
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
    let found = violations(&after_repository_code(&step))?;
    assert_eq!(found, Vec::<String>::new());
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
