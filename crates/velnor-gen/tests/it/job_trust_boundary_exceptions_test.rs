// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::{Value, json};

use crate::golden::samples;
use crate::io::{Scratch, TestResult};
use crate::job_trust_boundary::violations;
use crate::job_trust_boundary_exception_guards::{
    build_assets_guard, image_publish_guard, qualification_guard,
};
use crate::job_trust_boundary_exceptions::{Check, Guard, entries, guard, listed_and_allowed};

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
    let (_, allowed) = listed_and_allowed(Check::Ordered)?;
    for sample in ["qualification", "velnor-new"] {
        let text = fs::read_to_string(
            samples()
                .join(sample)
                .join("expected/.github/workflows/qualification.yml"),
        )?;
        let found = violations(&text)?;
        for id in QUALIFICATION_JOBS {
            let prefix = format!("{id}: ");
            let matching: Vec<_> = found
                .iter()
                .filter(|item| item.starts_with(&prefix))
                .collect();
            assert!(!matching.is_empty(), "{sample}/{id} has no violation");
            for violation in matching {
                let key = format!("{sample}/qualification.yml: {violation}");
                assert!(allowed.contains(&key), "exception rejected: {key}");
            }
        }
    }

    let text = fs::read_to_string(
        samples().join("declared-workflows/expected/.github/workflows/release-checks.yml"),
    )?;
    let expected = "assets: reusable workflow runs repository code in a job that holds id-token or attestations write";
    assert!(
        violations(&text)?
            .iter()
            .any(|violation| violation == expected)
    );
    assert!(allowed.contains(&format!(
        "declared-workflows/release-checks.yml: {expected}"
    )));
    Ok(())
}

#[test]
fn qualification_exceptions_require_manual_dispatch_and_the_pinned_job_permissions() -> TestResult {
    for sample in ["qualification", "velnor-new"] {
        let workflow = read_sample(sample, "qualification.yml")?;
        for id in QUALIFICATION_JOBS {
            let job = &workflow["jobs"][*id];
            assert!(qualification_guard(&workflow, job, id), "{sample}/{id}");
            for trigger in [
                "pull_request",
                "pull_request_target",
                "push",
                "schedule",
                "workflow_call",
            ] {
                let mut changed = workflow.clone();
                changed["on"][trigger] = json!({});
                assert!(
                    !qualification_guard(&changed, job, id),
                    "{sample}/{id}: {trigger}"
                );
            }
            let mut changed = workflow.clone();
            changed["on"]
                .as_object_mut()
                .ok_or("triggers")?
                .remove("workflow_dispatch");
            assert!(
                !qualification_guard(&changed, job, id),
                "{sample}/{id}: no workflow_dispatch"
            );
            let permissions = job["permissions"].as_object().ok_or("permissions")?;
            for (scope, permission) in permissions {
                let mut changed = job.clone();
                changed["permissions"][scope] = if permission == "read" {
                    json!("write")
                } else {
                    json!("read")
                };
                assert!(
                    !qualification_guard(&workflow, &changed, id),
                    "{sample}/{id}: {scope}"
                );
            }
            let mut changed = job.clone();
            changed["permissions"]["packages"] = json!("write");
            assert!(
                !qualification_guard(&workflow, &changed, id),
                "{sample}/{id}: extra scope"
            );
            assert!(
                !qualification_guard(&workflow, &Value::Null, id),
                "{sample}/{id}: missing job"
            );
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
        .filter(|entry| matches!(entry.guard, Guard::BuildAssets))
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

#[test]
fn image_publish_exceptions_reject_secret_inputs_and_step_environment() -> TestResult {
    let exceptions = [
        ("image-ghcr", "image-cluster-svc-publish", "Build and push the cluster-svc image"),
        (
            "image-private-handoff",
            "image-cluster-svc-publish",
            "Build and push the cluster-svc image",
        ),
        ("image-plain", "image-plain-svc-publish", "Build and push the plain-svc image"),
        (
            "image-workspace",
            "image-multi-bin-svc-publish",
            "Build and push the multi-bin-svc image",
        ),
        ("image-workspace", "image-ops-job-publish", "Build and push the ops-job image"),
    ];
    for (sample, job_id, name) in exceptions {
        let workflow = read_sample(sample, "image.yml")?;
        let steps = workflow["jobs"][job_id]["steps"].as_array().ok_or("steps")?;
        let step_index = steps
            .iter()
            .position(|step| step["name"] == name)
            .ok_or("image publish step")?;
        let step = &steps[step_index];
        assert!(image_publish_guard(step), "{sample}/{job_id}");

        for key in ["secrets", "secret-files", "secret-envs", "build-contexts"] {
            let mut changed = workflow.clone();
            changed["jobs"][job_id]["steps"][step_index]["with"][key] =
                json!("${{ secrets.KEY }}");
            assert!(
                !image_publish_guard(&changed["jobs"][job_id]["steps"][step_index]),
                "{sample}/{job_id}: {key}"
            );
        }
        for build_arg in [
            "TOKEN=${{ secrets.DOCKERHUB_TOKEN }}",
            "TOKEN=${{ secrets['DOCKERHUB_TOKEN'] }}",
            "TOKEN=${{ github.token }}",
            "TOKEN=${{ env.GITHUB_TOKEN }}",
        ] {
            let mut changed = workflow.clone();
            changed["jobs"][job_id]["steps"][step_index]["with"]["build-args"] =
                json!(build_arg);
            assert!(
                !image_publish_guard(&changed["jobs"][job_id]["steps"][step_index]),
                "{sample}/{job_id}: {build_arg}"
            );
        }

        let mut changed = workflow.clone();
        changed["jobs"][job_id]["steps"][step_index]["env"] =
            json!({"TOKEN": "${{ secrets.DOCKERHUB_TOKEN }}"});
        assert!(
            !image_publish_guard(&changed["jobs"][job_id]["steps"][step_index]),
            "{sample}/{job_id}: env"
        );

        let mut changed = workflow.clone();
        changed["jobs"][job_id]["steps"][step_index]["uses"] =
            json!("docker/other-action@v1");
        assert!(
            !image_publish_guard(&changed["jobs"][job_id]["steps"][step_index]),
            "{sample}/{job_id}: action"
        );
    }
    Ok(())
}
