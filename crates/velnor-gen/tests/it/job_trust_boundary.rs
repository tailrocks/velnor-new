// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use serde_json::Value;

use crate::facts::TestResult;
use crate::golden::samples;
use crate::job_trust_boundary_credential::{WRITE_VIOLATION, write_job_violations};
use crate::job_trust_boundary_exceptions::{Class, found_jobs, listed_and_allowed};
use crate::job_trust_boundary_helpers::*;
use crate::job_trust_boundary_prelude::code_before_steps;
use crate::job_trust_boundary_taint::{Minted, bearing_outputs, tainted_reads};

pub(crate) fn violations(workflow: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let parsed: Value = crate::yaml_tree::document(workflow)?;
    let mut found = Vec::new();
    let workflow_token = token_reference(&parsed["env"]);
    let workflow_has_secret = value_references_secret(&parsed["env"]);
    let bearing = bearing_outputs(&parsed);
    for (id, job) in parsed["jobs"].as_object().ok_or("jobs")? {
        let inherited = workflow_token
            || token_reference(&job["env"])
            || token_reference(&job["services"])
            || token_reference(&job["container"]);
        let inherited_secret = workflow_has_secret
            || value_references_secret(&job["env"])
            || value_references_secret(&job["if"])
            || value_references_secret(&job["secrets"])
            || value_references_secret(&job["services"])
            || value_references_secret(&job["container"])
            || (calls_repository_workflow(job) && value_references_secret(&job["with"]))
            || job["secrets"] == "inherit";
        let mut executed =
            calls_repository_workflow(job) || !code_before_steps(id, job, &parsed).is_empty();
        if calls_repository_workflow(job) && reusable_workflow_has_credentials(job) {
            found.push(format!("{id}: reusable workflow carries a token"));
        }
        let minted = Minted::of(id, job);
        let mut exported = false;
        for (step, runs_code) in steps_with_code(id, job, &parsed) {
            if (executed || runs_code)
                && let Some(why) = needs_a_clean_job(
                    step,
                    inherited || exported || minted.read_by(step),
                    inherited_secret,
                )
            {
                found.push(format!("{id}: {} {why}", step["name"]));
            }
            executed |= runs_code;
            exported |= exports_a_credential(id, step);
        }
        if executed {
            for producer in tainted_reads(job, &bearing) {
                found.push(format!(
                    "{id}: reads a credential-bearing output of {producer} and runs repository code"
                ));
            }
        }
    }
    Ok(found)
}

pub(crate) fn secret_job_violations(
    workflow: &str,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let parsed: Value = crate::yaml_tree::document(workflow)?;
    let mut found = Vec::new();
    for (id, job) in parsed["jobs"].as_object().ok_or("jobs")? {
        let references_secret = value_references_secret(&parsed["env"])
            || value_references_secret(job)
            || value_references_secret(&job["secrets"])
            || job["secrets"] == "inherit";
        if !references_secret {
            continue;
        }
        if calls_repository_workflow(job) {
            found.push(secret_violation(
                id,
                job["name"].as_str().unwrap_or("reusable workflow"),
            ));
        }
        for code in code_before_steps(id, job, &parsed) {
            found.push(secret_violation(id, &code));
        }
        for (step, runs_code) in steps_with_code(id, job, &parsed) {
            if runs_code {
                found.push(secret_violation(
                    id,
                    step["name"].as_str().unwrap_or_default(),
                ));
            }
        }
    }
    Ok(found)
}

fn reusable_workflow_has_credentials(job: &Value) -> bool {
    let secrets = &job["secrets"];
    if !secrets.is_null()
        && secrets.as_str().is_none_or(|value| !value.is_empty())
        && secrets.as_object().is_none_or(|fields| !fields.is_empty())
    {
        return true;
    }
    job["with"].as_object().is_some_and(|inputs| {
        inputs.iter().any(|(name, value)| {
            let text = value.to_string().to_ascii_lowercase();
            let name = name.to_ascii_lowercase();
            (["token", "secret", "password", "api_key", "api-key"]
                .iter()
                .any(|part| name.contains(part))
                && !value.is_null()
                && value != "")
                || text.contains("${{")
                || value_references_secret(value)
        })
    })
}

pub(crate) fn exception_differences<'a>(
    found: &'a BTreeSet<String>,
    listed: &'a BTreeSet<String>,
    allowed: &'a BTreeSet<String>,
) -> (Vec<&'a String>, Vec<&'a String>) {
    (
        found.difference(allowed).collect(),
        listed.difference(found).collect(),
    )
}

pub(crate) fn exception_verdict(
    found: &BTreeSet<String>,
    listed: &BTreeSet<String>,
    allowed: &BTreeSet<String>,
) -> Result<(), String> {
    let (unlisted, stale) = exception_differences(found, listed, allowed);
    if unlisted.is_empty() && stale.is_empty() {
        return Ok(());
    }
    Err(format!(
        "unlisted violations: {unlisted:#?}\nlisted exceptions that no longer occur: {stale:#?}"
    ))
}

type Scan = fn(&str) -> Result<Vec<String>, Box<dyn std::error::Error>>;

fn found_in_every_workflow(
    scan: Scan,
) -> Result<BTreeMap<String, Vec<String>>, Box<dyn std::error::Error>> {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (id, path) in crate::job_trust_boundary_view::all_workflow_files()? {
        let lines = crate::job_trust_boundary_location::in_workflow(&id, || {
            scan(&fs::read_to_string(&path)?)
        })?;
        for key in found_jobs(&id, &lines) {
            let prefix = format!("{}: ", key.rsplit(": ").next().unwrap_or_default());
            found.entry(key).or_default().extend(
                lines
                    .iter()
                    .filter(|line| line.starts_with(&prefix))
                    .cloned(),
            );
        }
    }
    Ok(found)
}

fn the_verdict_of(class: Class, scan: Scan) -> TestResult {
    let found = found_in_every_workflow(scan)?;
    let (listed, allowed) = listed_and_allowed(class)?;
    let keys: BTreeSet<String> = found.keys().cloned().collect();
    exception_verdict(&keys, &listed, &allowed).map_err(|error| {
        let details: Vec<_> = found
            .iter()
            .filter(|(key, _)| !allowed.contains(*key))
            .collect();
        format!("{error}\nthe violations of the unlisted jobs: {details:#?}")
    })?;
    Ok(())
}

#[test]
fn no_token_or_verdict_step_follows_repository_code_in_the_same_job() -> TestResult {
    the_verdict_of(Class::Token, violations)
}

#[test]
fn no_job_that_references_a_secret_runs_repository_code() -> TestResult {
    the_verdict_of(Class::Secret, secret_job_violations)
}

#[test]
fn a_secret_reached_through_an_index_or_to_json_is_a_secret() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        for reference in ["secrets['KEY']", "toJSON(secrets)"] {
            let workflow = format!(
                "jobs:\n  j:\n    steps:\n      - name: mint\n        env:\n          VELNOR_APP_PRIVATE_KEY: ${{{{ {reference} }}}}\n        run: '. \"$VELNOR_EXEC\" plan'\n      - name: build\n        run: cargo build\n"
            );
            assert_eq!(
                secret_job_violations(&workflow)?,
                vec![secret_violation("j", "build")],
                "{reference}"
            );
        }
        Ok(())
    })
}

#[test]
fn a_secret_step_before_a_cargo_step_is_a_violation() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let workflow = "jobs:\n  j:\n    steps:\n      - name: mint\n        env:\n          VELNOR_APP_PRIVATE_KEY: ${{ secrets.DEPLOY_KEY }}\n        run: '. \"$VELNOR_EXEC\" plan'\n      - name: build\n        run: cargo build\n";
        assert_eq!(
            secret_job_violations(workflow)?,
            vec!["j: references a secret and runs repository code in \"build\"".to_owned()]
        );
        Ok(())
    })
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
fn a_job_that_holds_a_write_permission_and_runs_repository_code_is_a_violation() -> TestResult {
    for scope in ["id-token", "attestations", "contents", "packages"] {
        let workflow = format!(
            "jobs:\n  j:\n    permissions:\n      {scope}: write\n    steps:\n      - name: build\n        run: cargo build\n"
        );
        assert_eq!(
            write_job_violations(&workflow)?,
            vec![format!("j: \"build\" {WRITE_VIOLATION}")]
        );
    }
    let read_only = "jobs:\n  j:\n    permissions:\n      id-token: read\n      contents: read\n    steps:\n      - name: build\n        run: cargo build\n";
    assert_eq!(write_job_violations(read_only)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_build_step_injected_into_a_generated_attest_job_is_a_violation() -> TestResult {
    let path = samples().join("release-bin-attest/expected/.github/workflows/release.yml");
    let marker = "      - name: Write SHA256SUMS\n";
    let injected = fs::read_to_string(path)?.replacen(
        marker,
        &format!("      - name: Build\n        run: cargo build\n{marker}"),
        1,
    );
    assert_eq!(
        write_job_violations(&injected)?,
        vec![format!("sums-app: \"Build\" {WRITE_VIOLATION}")]
    );
    Ok(())
}

#[test]
fn registry_credentials_anywhere_in_the_job_make_repository_code_a_violation() -> TestResult {
    for field in [
        "container:\n      image: alpine:3.24.4@sha256:0f49f331d9212aff11b932863be4eb01cdf962969aa86dab7d1ee21ac6f5f52b\n      credentials:\n        password: ${{ secrets.REGISTRY }}",
        "services:\n      db:\n        image: redis:8.10.2-alpine@sha256:16b124a2d3eacd620d917ead6fd26cbf1f1d7117fa94122398971931cfe2d403\n        credentials:\n          password: ${{ secrets.REGISTRY }}",
    ] {
        let workflow = format!(
            "jobs:\n  j:\n    {field}\n    steps:\n      - name: build\n        run: cargo build\n"
        );
        assert_eq!(
            secret_job_violations(&workflow)?,
            vec![secret_violation("j", "build")],
            "{field}"
        );
    }
    let harmless = "jobs:\n  j:\n    container:\n      image: example\n      credentials:\n        password: public\n    steps:\n      - name: build\n        run: cargo build\n";
    assert_eq!(secret_job_violations(harmless)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn reusable_workflow_calls_with_explicit_credentials_are_token_holders() -> TestResult {
    for field in [
        "with:\n      token: ${{ github.token }}",
        "with:\n      token: ${{ github['token'] }}",
        "with:\n      token: literal-token",
        "with:\n      input: ${{ toJSON(github) }}",
        "with:\n      input: ${{ steps.login.outputs['password'] }}",
        "secrets:\n      api_key: ${{ secrets.API_KEY }}",
        "secrets:\n      api_key: literal-secret",
        "secrets: inherit",
    ] {
        let workflow = format!(
            "jobs:\n  j:\n    uses: org/repo/.github/workflows/build.yml@main\n    {field}\n"
        );
        assert_eq!(
            violations(&workflow)?,
            vec!["j: reusable workflow carries a token".to_owned()],
            "{field}"
        );
    }
    let harmless = "jobs:\n  j:\n    uses: org/repo/.github/workflows/build.yml@main\n    with:\n      target: debug\n";
    assert_eq!(violations(harmless)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn no_job_that_holds_a_write_permission_runs_repository_code() -> TestResult {
    the_verdict_of(
        Class::Write,
        crate::job_trust_boundary_credential::write_job_violations,
    )
}

#[test]
fn no_credentialed_job_has_an_unreviewed_env() -> TestResult {
    let mut found = BTreeSet::new();
    for (id, path) in crate::job_trust_boundary_view::all_workflow_files()? {
        for violation in crate::job_trust_boundary_credential::credential_env_violations(
            &fs::read_to_string(&path)?,
        )? {
            found.insert(format!("{id}: {violation}"));
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    Ok(())
}
