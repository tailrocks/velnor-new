// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;

use serde_json::{Value, json};

use crate::golden::samples;
use crate::io::TestResult;
use crate::job_trust_boundary::violations;
use crate::job_trust_boundary_exceptions::{Check, listed_and_allowed};
use crate::job_trust_boundary_view::{repository_workflows, view_matches};

fn sample(id: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let (name, file) = id.split_once('/').ok_or("id")?;
    let path = samples().join(name).join("expected/.github/workflows").join(file);
    Ok(crate::yaml_tree::document(&fs::read_to_string(path)?)?)
}

#[test]
fn a_job_level_continue_on_error_on_a_verification_job_changes_the_view() -> TestResult {
    for (id, job) in [("release-host-archive/release.yml", "verify-host"), ("release-bin-attest/release.yml", "verify-app")] {
        let mut workflow = sample(id)?;
        assert!(view_matches(id, &workflow), "{id}: control");
        workflow["jobs"][job]["continue-on-error"] = json!(true);
        assert!(!view_matches(id, &workflow), "{id} {job}");
    }
    Ok(())
}

#[test]
fn every_job_and_workflow_key_changes_the_view() -> TestResult {
    let id = "release-host-archive/release.yml";
    let job = "verify-host";
    let job_changes = [
        ("runs-on", json!(["self-hosted", "velnor"])),
        ("continue-on-error", json!(true)),
        ("cache-mode", json!("write")),
        ("timeout-minutes", json!(600)),
        ("concurrency", json!({"group": "x"})),
        ("snapshot", json!("velnor-image")),
        ("services", json!({"svc": {"image": "ghcr.io/acme/svc:pr"}})),
    ];
    for (key, value) in job_changes {
        let mut workflow = sample(id)?;
        workflow["jobs"][job][key] = value;
        assert!(!view_matches(id, &workflow), "job {key}");
    }
    for (key, value) in [("concurrency", json!({"group": "x"})), ("cache-mode", json!("write"))] {
        let mut workflow = sample(id)?;
        workflow[key] = value;
        assert!(!view_matches(id, &workflow), "workflow {key}");
    }
    let mut workflow = sample(id)?;
    workflow["on"]["pull_request_target"] = json!({});
    assert!(!view_matches(id, &workflow), "workflow on");
    Ok(())
}

#[test]
fn every_generated_repository_workflow_has_a_view() -> TestResult {
    let workflows = repository_workflows();
    assert!(workflows.len() >= 5, "{workflows:?}");
    for (id, path) in workflows {
        let workflow = crate::yaml_tree::document(&fs::read_to_string(path)?)?;
        assert!(view_matches(&id, &workflow), "{id}");
    }
    Ok(())
}

#[test]
fn the_generated_repository_workflows_have_no_unlisted_violation() -> TestResult {
    let (_, allowed) = listed_and_allowed(Check::Ordered)?;
    let mut unlisted = BTreeSet::new();
    for (id, path) in repository_workflows() {
        let text = fs::read_to_string(path)?;
        for violation in crate::job_trust_boundary_ordered_corpus::unlisted(&id, &text)? {
            let key = format!("{id}: {violation}");
            if !allowed.contains(&key) {
                unlisted.insert(key);
            }
        }
    }
    assert!(unlisted.is_empty(), "{unlisted:?}");
    Ok(())
}

#[test]
fn a_services_credential_of_the_job_token_is_a_token() -> TestResult {
    let build = json!({"name": "build", "run": "make test"});
    let services = |password: &str| json!({"db": {"image": "ghcr.io/acme/db:pr", "credentials": {"username": "x", "password": password}}});
    for password in ["${{ github.token }}", "${{ GITHUB.TOKEN }}", "${{ github['token'] }}"] {
        let workflow = json!({"jobs": {"j": {"services": services(password), "steps": [build.clone()]}}});
        assert_eq!(violations(&workflow.to_string())?, vec!["j: \"build\" carries a token".to_owned()], "{password}");
    }
    let container = json!({"jobs": {"j": {"container": {"image": "ghcr.io/acme/c:pr", "credentials": {"username": "x", "password": "${{ github.token }}"}}, "steps": [build.clone()]}}});
    assert_eq!(violations(&container.to_string())?, vec!["j: \"build\" carries a token".to_owned()]);
    let control = json!({"jobs": {"j": {"services": services("${{ vars.REGISTRY_PASSWORD }}"), "steps": [build]}}});
    assert_eq!(violations(&control.to_string())?, Vec::<String>::new());
    Ok(())
}
