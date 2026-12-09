// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;

use serde_json::Value;

use crate::facts::TestResult;
use crate::golden::{sample_dirs, samples};
use crate::job_trust_boundary_exceptions::{Check, listed_and_allowed};
use crate::job_trust_boundary_helpers::*;
use crate::job_trust_boundary_ordered_corpus::unclassified;
use crate::job_trust_boundary_ordered_table::classes;
use crate::job_trust_boundary_ordered_classes::{ORDERED_VIOLATION, exempt_after_repository_code};

pub(crate) fn violations(workflow: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let parsed: Value = crate::yaml_tree::document(workflow)?;
    let mut found = Vec::new();
    let workflow_token = token_reference(&parsed["env"]);
    let workflow_has_secret = value_references_secret(&parsed["env"]);
    for (id, job) in parsed["jobs"].as_object().ok_or("jobs")? {
        let inherited = workflow_token
            || token_reference(&job["env"])
            || token_reference(&job["services"])
            || token_reference(&job["container"]);
        let inherited_secret = workflow_has_secret
            || value_references_secret(&job["env"])
            || value_references_secret(&job["if"])
            || value_references_secret(&job["secrets"])
            || (calls_repository_workflow(job) && value_references_secret(&job["with"]))
            || job["secrets"] == "inherit";
        let provenance = holds_provenance_write(job, &parsed);
        let mut executed = calls_repository_workflow(job);
        if provenance && executed {
            found.push(format!("{id}: reusable workflow {PROVENANCE_VIOLATION}"));
        }
        if job["uses"].as_str().is_some_and(|uses| uses.starts_with("./")) && !provenance && callers_grants_write(job, &parsed) {
            found.push(format!("{id}: local reusable workflow runs with the caller's write grants"));
        }
        if executed && reusable_workflow_has_credentials(job) {
            found.push(format!("{id}: reusable workflow carries a token"));
        }
        for (step, runs_code) in steps_with_code(job, &parsed) {
            if (executed || runs_code)
                && let Some(why) = needs_a_clean_job(step, inherited, inherited_secret)
            {
                found.push(format!("{id}: {} {why}", step["name"]));
            } else if executed && !exempt_after_repository_code(step, runs_code) {
                found.push(format!("{id}: {} {ORDERED_VIOLATION}", step["name"]));
            }
            if provenance && runs_code {
                found.push(format!("{id}: {} {PROVENANCE_VIOLATION}", step["name"]));
            }
            executed |= runs_code;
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
        for (step, runs_code) in steps_with_code(job, &parsed) {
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

#[test]
fn no_token_or_verdict_step_follows_repository_code_in_the_same_job() -> TestResult {
    let mut found = BTreeSet::new();
    let mut used = BTreeSet::new();
    for (id, path) in crate::job_trust_boundary_view::all_workflow_files()? {
        let text = fs::read_to_string(&path)?;
        let remaining = unclassified(&id, &text, violations(&text)?, &mut used)?;
        for violation in remaining {
            found.insert(format!("{id}: {violation}"));
        }
    }
    let redundant: Vec<String> = classes()
        .enumerate()
        .filter(|(index, _)| !used.contains(index))
        .map(|(_, class)| format!("{:?}", class.shape))
        .collect();
    assert!(redundant.is_empty(), "classes that no step needs, deleting each changes nothing: {redundant:#?}");
    let (listed, allowed) = listed_and_allowed(Check::Ordered)?;
    exception_verdict(&found, &listed, &allowed)?;
    Ok(())
}

const LEGACY_PER_JOB_TOKEN: [(&str, &str, &str); 6] = [
    (
        "image-ghcr/image.yml",
        "image-cluster-svc-build",
        "Compile cluster-svc with zigbuild",
    ),
    ("image-ghcr/ci.yml", "rust", "Format"),
    ("image-ghcr/ci.yml", "rust", "Lint"),
    ("image-ghcr/ci.yml", "rust", "Documentation"),
    ("image-ghcr/ci.yml", "rust", "Check cluster-svc alone"),
    ("image-ghcr/ci.yml", "rust", "Test"),
];

#[test]
fn no_job_that_references_a_secret_runs_repository_code() -> TestResult {
    let mut found = BTreeSet::new();
    for dir in sample_dirs(&samples())? {
        let sample = dir
            .file_name()
            .ok_or("sample")?
            .to_string_lossy()
            .into_owned();
        let Ok(entries) = fs::read_dir(dir.join("expected/.github/workflows")) else {
            continue;
        };
        for entry in entries {
            let path = entry?.path();
            let file = path
                .file_name()
                .ok_or("workflow")?
                .to_string_lossy()
                .into_owned();
            for violation in secret_job_violations(&fs::read_to_string(&path)?)? {
                found.insert(format!("{sample}/{file}: {violation}"));
            }
        }
    }
    let (mut listed, mut allowed) = listed_and_allowed(Check::Secret)?;
    let legacy: BTreeSet<String> = LEGACY_PER_JOB_TOKEN
        .iter()
        .map(|(file, job, step)| format!("{file}: {}", secret_violation(job, step)))
        .collect();
    listed.extend(legacy.iter().cloned());
    allowed.extend(legacy);
    exception_verdict(&found, &listed, &allowed)?;
    Ok(())
}

#[test]
fn a_secret_reached_through_an_index_or_to_json_is_a_secret() -> TestResult {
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
}

#[test]
fn a_secret_step_before_a_cargo_step_is_a_violation() -> TestResult {
    let workflow = "jobs:\n  j:\n    steps:\n      - name: mint\n        env:\n          VELNOR_APP_PRIVATE_KEY: ${{ secrets.RELEASE_APP_PRIVATE_KEY }}\n        run: '. \"$VELNOR_EXEC\" plan'\n      - name: build\n        run: cargo build\n";
    assert_eq!(
        secret_job_violations(workflow)?,
        vec!["j: references a secret and runs repository code in \"build\"".to_owned()]
    );
    Ok(())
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
fn an_unknown_step_injected_after_the_tests_of_a_generated_workflow_is_a_violation() -> TestResult {
    let path = samples().join("two-roots/expected/.github/workflows/ci.yml");
    let marker = "      - name: Upload cache metrics\n";
    let injected = fs::read_to_string(path)?.replacen(
        marker,
        &format!("      - name: Verify\n        run: frobnicate --verdict\n{marker}"),
        1,
    );
    let found = crate::job_trust_boundary_ordered_corpus::unlisted("two-roots/ci.yml", &injected)?;
    assert_eq!(found, vec!["rust-root: \"Verify\" follows repository code".to_owned()]);
    Ok(())
}

#[test]
fn a_job_that_holds_provenance_write_and_runs_repository_code_is_a_violation() -> TestResult {
    for scope in PROVENANCE_SCOPES {
        let workflow = format!(
            "jobs:\n  j:\n    permissions:\n      {scope}: write\n    steps:\n      - name: build\n        run: cargo build\n"
        );
        assert_eq!(
            violations(&workflow)?,
            vec![format!("j: \"build\" {PROVENANCE_VIOLATION}")]
        );
    }
    let read_only = "jobs:\n  j:\n    permissions:\n      id-token: read\n      contents: read\n    steps:\n      - name: build\n        run: cargo build\n";
    assert_eq!(violations(read_only)?, Vec::<String>::new());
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
    let found = crate::job_trust_boundary_ordered_corpus::unlisted("release-bin-attest/release.yml", &injected)?;
    assert_eq!(
        found,
        vec![
            format!("sums-app: \"Build\" {PROVENANCE_VIOLATION}"),
            "sums-app: \"Write SHA256SUMS\" follows repository code".to_owned(),
            "sums-app: \"Attest the build provenance of app\" follows repository code".to_owned(),
        ]
    );
    Ok(())
}

#[test]
fn registry_credentials_anywhere_in_the_job_make_repository_code_a_violation() -> TestResult {
    for field in [
        "container:\n      image: example\n      credentials:\n        password: ${{ secrets.REGISTRY }}",
        "services:\n      db:\n        image: example\n        credentials:\n          password: ${{ secrets.REGISTRY }}",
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
