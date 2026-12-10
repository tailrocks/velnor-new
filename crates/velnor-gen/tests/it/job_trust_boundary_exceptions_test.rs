// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::{Value, json};

use crate::golden::samples;
use crate::io::{Scratch, TestResult};
use crate::job_trust_boundary::violations;
use crate::job_trust_boundary_credential::write_job_violations;
use crate::job_trust_boundary_exception_guards::build_assets_guard;
use crate::job_trust_boundary_exceptions::{Class, entries, found_jobs, guard, listed_and_allowed};

const QUALIFICATION_JOBS: &[&str] = &[
    "oidc-hosted",
    "oidc-scale-set",
    "cancel-service-check",
    "cancel-service-hosted",
    "cancel-service-scale-set",
    "stable-sources-producer-linux",
    "stable-sources-linux-warm",
    "stable-sources-linux-cold",
];

fn read_sample(sample: &str, file: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let path = samples()
        .join(sample)
        .join("expected/.github/workflows")
        .join(file);
    Ok(crate::yaml_tree::document(&fs::read_to_string(path)?)?)
}

#[test]
fn qualification_and_build_assets_violations_are_registered_as_accepted() -> TestResult {
    let (_, token) = listed_and_allowed(Class::Token)?;
    let (_, write) = listed_and_allowed(Class::Write)?;
    for sample in ["qualification", "velnor-new"] {
        let id = format!("{sample}/qualification.yml");
        let text = fs::read_to_string(samples().join(sample).join("expected/.github/workflows/qualification.yml"))?;
        let by_token = found_jobs(&id, &violations(&text)?);
        let by_write = found_jobs(&id, &write_job_violations(&text)?);
        for job in QUALIFICATION_JOBS {
            let key = format!("{id}: {job}");
            assert!(by_token.contains(&key) || by_write.contains(&key), "{key} has no violation");
        }
        assert!(by_token.iter().all(|key| token.contains(key)), "an unaccepted token violation: {by_token:?}");
        assert!(by_write.iter().all(|key| write.contains(key)), "an unaccepted write violation: {by_write:?}");
    }
    let text = fs::read_to_string(samples().join("declared-workflows/expected/.github/workflows/release-checks.yml"))?;
    let key = "declared-workflows/release-checks.yml: assets".to_owned();
    assert!(found_jobs("declared-workflows/release-checks.yml", &write_job_violations(&text)?).contains(&key));
    assert!(write.contains(&key));
    assert!(token.contains(&key));
    Ok(())
}

#[test]
fn qualification_exceptions_require_manual_dispatch_and_the_pinned_job_permissions() -> TestResult {
    for sample in ["qualification", "velnor-new"] {
        let workflow = read_sample(sample, "qualification.yml")?;
        let workflows = samples().join(sample).join("expected/.github/workflows");
        for entry in entries().filter(|entry| entry.workflow == format!("{sample}/qualification.yml")) {
            let id = entry.job;
            assert!(guard(&workflow, entry, &workflows), "{sample}/{id}");
            for trigger in ["pull_request", "pull_request_target", "push", "schedule", "workflow_call"] {
                let mut changed = workflow.clone();
                changed["on"][trigger] = json!({});
                assert!(!guard(&changed, entry, &workflows), "{sample}/{id}: {trigger}");
            }
            let mut changed = workflow.clone();
            changed["on"].as_object_mut().ok_or("triggers")?.remove("workflow_dispatch");
            assert!(!guard(&changed, entry, &workflows), "{sample}/{id}: no workflow_dispatch");
            let permissions = workflow["jobs"][id]["permissions"].as_object().ok_or("permissions")?;
            for (scope, permission) in permissions {
                let mut changed = workflow.clone();
                changed["jobs"][id]["permissions"][scope] = if permission == "read" { json!("write") } else { json!("read") };
                assert!(!guard(&changed, entry, &workflows), "{sample}/{id}: {scope}");
            }
            let mut changed = workflow.clone();
            changed["jobs"][id]["permissions"]["packages"] = json!("write");
            assert!(!guard(&changed, entry, &workflows), "{sample}/{id}: extra scope");
            let mut missing = workflow.clone();
            missing["jobs"].as_object_mut().ok_or("jobs")?.remove(id);
            assert!(!guard(&missing, entry, &workflows), "{sample}/{id}: missing job");
        }
    }
    Ok(())
}

#[test]
fn build_assets_exception_requires_local_call_and_attest_only_provenance_permissions() -> TestResult
{
    let caller = read_sample("declared-workflows", "release-checks.yml")?;
    let job = &caller["jobs"]["assets"];
    let scratch = Scratch::new("build-assets-exception")?;
    let workflows = scratch.repo();
    let original = fs::read_to_string(
        samples().join("declared-workflows/expected/.github/workflows/build-assets.yml"),
    )?;
    let reusable_path = workflows.join("build-assets.yml");
    fs::write(&reusable_path, &original)?;
    assert!(build_assets_guard(job, &workflows));

    for target in [
        "owner/repo/.github/workflows/build-assets.yml@main",
        "./.github/workflows/missing.yml",
        "./.github/workflows/../build-assets.yml",
    ] {
        let mut changed = job.clone();
        changed["uses"] = json!(target);
        assert!(!build_assets_guard(&changed, &workflows), "{target}");
    }

    for scope in ["id-token", "attestations"] {
        let marker = format!("      {scope}: write\n");
        let changed = original.replacen(&marker, "", 1);
        assert_ne!(changed, original);
        fs::write(&reusable_path, changed)?;
        assert!(!build_assets_guard(job, &workflows), "attest lacks {scope}");
        for other in ["build", "smoke"] {
            let marker = match other {
                "build" => "  build:\n    permissions:\n      contents: read\n",
                _ => "    permissions: {}\n    cache-mode: read\n",
            };
            let replacement = match other {
                "build" => format!("{marker}      {scope}: write\n"),
                _ => format!("    permissions:\n      {scope}: write\n    cache-mode: read\n"),
            };
            let changed = original.replacen(marker, &replacement, 1);
            assert_ne!(changed, original);
            fs::write(&reusable_path, changed)?;
            assert!(
                !build_assets_guard(job, &workflows),
                "{other} receives {scope}"
            );
        }
        let changed = original
            .replacen(
                "permissions: {}\njobs:",
                &format!("permissions:\n  {scope}: write\njobs:"),
                1,
            )
            .replacen(
                "    permissions: {}\n    cache-mode: read\n",
                "    cache-mode: read\n",
                1,
            );
        assert_ne!(changed, original);
        fs::write(&reusable_path, changed)?;
        assert!(
            !build_assets_guard(job, &workflows),
            "smoke inherits {scope}"
        );
    }
    Ok(())
}

#[test]
fn build_assets_exception_rejects_forwarded_credentials() -> TestResult {
    let caller = read_sample("declared-workflows", "release-checks.yml")?;
    let workflows = samples().join("declared-workflows/expected/.github/workflows");
    let exceptions: Vec<_> = entries()
        .filter(|entry| entry.workflow == "declared-workflows/release-checks.yml" && entry.job == "assets")
        .collect();
    assert_eq!(exceptions.len(), 2);
    assert!(
        exceptions
            .iter()
            .all(|entry| guard(&caller, entry, &workflows))
    );

    for (field, value) in [
        ("secrets", json!("inherit")),
        ("secrets", json!({"key": "${{ secrets.KEY }}"})),
        ("secrets", json!({"key": "literal-secret"})),
        (
            "with",
            json!({"dry_run": false, "version": "${{ github.sha }}", "token": "literal-token"}),
        ),
        (
            "with",
            json!({"dry_run": false, "version": "${{ github.sha }}", "extra": "${{ secrets.KEY }}"}),
        ),
        (
            "with",
            json!({"dry_run": false, "version": "${{ secrets.KEY }}"}),
        ),
    ] {
        let mut changed = caller.clone();
        changed["jobs"]["assets"][field] = value.clone();
        assert!(
            violations(&serde_json::to_string(&changed)?)?
                .iter()
                .any(|violation| violation == "assets: reusable workflow carries a token"),
            "{field}: {value}"
        );
        assert!(
            exceptions
                .iter()
                .all(|entry| !guard(&changed, entry, &workflows)),
            "{field}: {value}"
        );
    }
    Ok(())
}

