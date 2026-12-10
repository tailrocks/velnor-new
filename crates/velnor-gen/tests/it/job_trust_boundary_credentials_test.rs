// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;

use crate::facts::TestResult;
use crate::job_trust_boundary::{secret_job_violations, violations};
use crate::job_trust_boundary_exceptions::{Class, found_jobs, listed_and_allowed};
use crate::job_trust_boundary_view::repository_workflows;

const BUILD_AFTER: &str = "    steps:\n      - name: build\n        run: cargo build\n";

#[test]
fn a_secret_in_registry_credentials_makes_repository_code_in_the_job_a_violation() -> TestResult {
    for (kind, credentials) in [
        ("services", "    services:\n      db:\n        image: example\n        credentials:\n          username: bot\n          password: ${{ secrets.REGISTRY }}\n"),
        ("container", "    container:\n      image: example\n      credentials:\n        username: bot\n        password: ${{ secrets.REGISTRY }}\n"),
        ("services with a bracketed secret", "    services:\n      db:\n        image: example\n        credentials:\n          password: ${{ secrets['REGISTRY'] }}\n"),
        ("container with a spaced secret", "    container:\n      image: example\n      credentials:\n        password: ${{secrets .REGISTRY}}\n"),
    ] {
        let workflow = format!("jobs:\n  j:\n{credentials}{BUILD_AFTER}");
        assert_eq!(
            violations(&workflow)?,
            vec!["j: \"build\" carries a token".to_owned()],
            "{kind}"
        );
    }
    Ok(())
}

#[test]
fn registry_credentials_that_are_not_secrets_leave_repository_code_alone() -> TestResult {
    for credentials in [
        "    services:\n      db:\n        image: example\n        credentials:\n          password: public\n",
        "    container:\n      image: example\n      credentials:\n        password: public\n",
    ] {
        let workflow = format!("jobs:\n  j:\n{credentials}{BUILD_AFTER}");
        assert_eq!(violations(&workflow)?, Vec::<String>::new());
        assert_eq!(secret_job_violations(&workflow)?, Vec::<String>::new());
    }
    Ok(())
}

#[test]
fn the_secret_rule_covers_every_generated_repository_workflow() -> TestResult {
    let (listed, allowed) = listed_and_allowed(Class::Secret)?;
    let mut found = BTreeSet::new();
    let workflows = repository_workflows()?;
    assert!(workflows.len() >= 5, "{workflows:?}");
    for (id, path) in workflows {
        let text = fs::read_to_string(path)?;
        found.extend(found_jobs(&id, &crate::job_trust_boundary_location::in_workflow(&id, || secret_job_violations(&text))?));
    }
    let repository = |set: &BTreeSet<String>| -> BTreeSet<String> {
        set.iter().filter(|key| key.starts_with("repository/")).cloned().collect()
    };
    let (found, listed, allowed) = (found, repository(&listed), repository(&allowed));
    let unlisted: Vec<_> = found.difference(&allowed).collect();
    let stale: Vec<_> = listed.difference(&found).collect();
    assert!(
        unlisted.is_empty() && stale.is_empty(),
        "repository jobs that hold a secret and run repository code without an exception: {unlisted:#?}\nlisted repository exceptions that no longer occur: {stale:#?}"
    );
    Ok(())
}
