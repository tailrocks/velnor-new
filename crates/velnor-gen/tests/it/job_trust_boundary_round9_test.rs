// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;

use serde_json::json;

use crate::io::TestResult;
use crate::job_trust_boundary::violations;
use crate::job_trust_boundary_exceptions::{Class, found_jobs, listed_and_allowed};
use crate::job_trust_boundary_view::repository_workflows;

#[test]
fn the_generated_repository_workflows_have_no_unlisted_violation() -> TestResult {
    let (_, allowed) = listed_and_allowed(Class::Token)?;
    let mut unlisted = BTreeSet::new();
    for (id, path) in repository_workflows()? {
        let text = fs::read_to_string(path)?;
        for key in found_jobs(&id, &crate::job_trust_boundary_location::in_workflow(&id, || crate::job_trust_boundary::violations(&text))?) {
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
