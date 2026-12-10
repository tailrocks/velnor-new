// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::json;

use crate::facts::TestResult;
use crate::job_trust_boundary_scan::{ENV_SCAN, SECRET_SCAN, Scratch, TOKEN_SCAN, WRITE_SCAN, fails_naming, passes, samples_copy, scan, workflows_copy};

const HANDWRITTEN: &str = "handwritten-scope-probe.yml";

fn probe(permissions: serde_json::Value, env: serde_json::Value) -> String {
    let mut workflow = json!({
        "name": "Probe",
        "on": "push",
        "jobs": {"j": {"runs-on": "ubuntu-26.04", "steps": [
            {"name": "Mint", "env": {"K": "${{ secrets.K }}"}, "run": "echo minted"},
            {"name": "Build", "run": "cargo build"}
        ]}}
    });
    workflow["permissions"] = permissions;
    workflow["jobs"]["j"]["env"] = env;
    workflow.to_string()
}

#[test]
fn a_hand_written_workflow_with_a_secret_and_code_is_scanned() -> TestResult {
    let scratch = Scratch::new("scope-secret")?;
    let samples = samples_copy(&scratch, &[])?;
    let workflows = workflows_copy(&scratch)?;
    passes("the unchanged repository", &scan(SECRET_SCAN, Some(&samples), Some(&workflows))?);
    fs::write(workflows.join(HANDWRITTEN), probe(json!({"contents": "read"}), json!({})))?;
    fails_naming("a hand-written workflow", &scan(SECRET_SCAN, Some(&samples), Some(&workflows))?, &["repository/handwritten-scope-probe.yml", "j"]);
    Ok(())
}

#[test]
fn a_hand_written_workflow_with_write_and_code_is_scanned() -> TestResult {
    let scratch = Scratch::new("scope-write")?;
    let samples = samples_copy(&scratch, &[])?;
    let workflows = workflows_copy(&scratch)?;
    fs::write(workflows.join(HANDWRITTEN), probe(json!({"contents": "write"}), json!({})))?;
    fails_naming("a hand-written write job", &scan(WRITE_SCAN, Some(&samples), Some(&workflows))?, &["repository/handwritten-scope-probe.yml", "j"]);
    Ok(())
}

#[test]
fn a_hand_written_workflow_with_an_unreviewed_env_is_scanned() -> TestResult {
    let scratch = Scratch::new("scope-env")?;
    let samples = samples_copy(&scratch, &[])?;
    let workflows = workflows_copy(&scratch)?;
    fs::write(workflows.join(HANDWRITTEN), probe(json!({"contents": "write"}), json!({"BASH_ENV": "./evil.sh"})))?;
    fails_naming("a hand-written env", &scan(ENV_SCAN, Some(&samples), Some(&workflows))?, &["repository/handwritten-scope-probe.yml", "BASH_ENV"]);
    Ok(())
}

#[test]
fn a_hand_written_workflow_with_a_token_step_after_code_is_scanned() -> TestResult {
    let scratch = Scratch::new("scope-token")?;
    let samples = samples_copy(&scratch, &[])?;
    let workflows = workflows_copy(&scratch)?;
    let workflow = json!({"name": "Probe", "on": "push", "permissions": {"contents": "read"}, "jobs": {"j": {"runs-on": "ubuntu-26.04", "steps": [
        {"name": "Build", "run": "cargo build"},
        {"name": "Publish", "env": {"GITHUB_TOKEN": "${{ github.token }}"}, "run": "gh release create"}
    ]}}});
    fs::write(workflows.join(HANDWRITTEN), workflow.to_string())?;
    fails_naming("a hand-written token step", &scan(TOKEN_SCAN, Some(&samples), Some(&workflows))?, &["repository/handwritten-scope-probe.yml", "Publish"]);
    Ok(())
}

#[test]
fn a_blank_env_value_is_not_a_credential_and_a_set_one_is() -> TestResult {
    let scratch = Scratch::new("scope-blank")?;
    let samples = samples_copy(&scratch, &[])?;
    let workflows = workflows_copy(&scratch)?;
    fs::write(workflows.join(HANDWRITTEN), probe(json!({"contents": "write"}), json!({"BASH_ENV": ""})))?;
    passes("a blank env value", &scan(ENV_SCAN, Some(&samples), Some(&workflows))?);
    fs::write(workflows.join(HANDWRITTEN), probe(json!({"contents": "write"}), json!({"BASH_ENV": "x"})))?;
    fails_naming("a set env value", &scan(ENV_SCAN, Some(&samples), Some(&workflows))?, &["BASH_ENV"]);
    fs::write(workflows.join(HANDWRITTEN), probe(json!({"contents": "write"}), json!({"PATH": ""})))?;
    fails_naming("a blank PATH", &scan(ENV_SCAN, Some(&samples), Some(&workflows))?, &["PATH"]);
    Ok(())
}
