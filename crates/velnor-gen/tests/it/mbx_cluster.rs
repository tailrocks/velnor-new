// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde_json::Value as Json;
use velnor_gen::GenerateError;
use velnor_rust::{DetectError, Reason};
use velnor_test_support::gh_expr::{Value, evaluate};

use crate::facts::TestResult;
use crate::job_trust_boundary_credential::{WRITE_VIOLATION, write_job_violations};
use crate::job_trust_boundary_helpers::runs_repository_code;
use crate::pipeline::{pin_helper, view, workflow};
use crate::yaml_tree::document;

const ON: &[u8] = b"[cache]\nmbx_remote = \"cluster\"\n";
const STEP: &str = "Use the cluster mbx cache";
const FIRST: &str = "0.1.129";
const SHAPES: [&str; 2] = ["", "shape = 'groups'\n"];

fn config(shape: &str) -> Vec<u8> {
    [shape.as_bytes(), ON].concat()
}

fn generated(config: Option<&[u8]>, helper: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut repo = view(&["Cargo.toml"], config)?;
    pin_helper(&mut repo, helper)?;
    workflow(&repo)
}

fn jobs(config: Option<&[u8]>) -> Result<Json, Box<dyn std::error::Error>> {
    Ok(document(&generated(config, FIRST)?)?["jobs"].clone())
}

fn steps(job: &Json) -> &[Json] {
    job["steps"].as_array().map_or(&[], Vec::as_slice)
}

fn cluster_step(job: &Json) -> Option<&Json> {
    steps(job).iter().find(|step| step["name"] == STEP)
}

fn ids(jobs: &Json, keep: impl Fn(&Json) -> bool) -> BTreeSet<String> {
    jobs.as_object()
        .into_iter()
        .flatten()
        .filter(|(_, job)| keep(job))
        .map(|(id, _)| id.clone())
        .collect()
}

fn context(
    runner: &'static str,
    event: &'static str,
    git_ref: &'static str,
    head: &'static str,
) -> impl Fn(&str) -> Result<Value, String> {
    move |path: &str| {
        Ok(Value::Str(
            match path {
                "runner.environment" => runner,
                "github.event_name" => event,
                "github.ref" => git_ref,
                "github.repository" => "owner/repo",
                "github.event.repository.default_branch" => "main",
                "github.event.pull_request.head.repo.full_name" => head,
                "steps.plan.outcome" => "success",
                "steps.plan.outputs.rust_root_mode" => "some",
                other => return Err(format!("unexpected context {other}")),
            }
            .to_owned(),
        ))
    }
}

fn the_step() -> Result<Json, Box<dyn std::error::Error>> {
    let jobs = jobs(Some(ON))?;
    jobs.as_object()
        .into_iter()
        .flatten()
        .find_map(|(_, job)| cluster_step(job).cloned())
        .ok_or_else(|| "no job has the cluster step".into())
}

#[test]
fn exactly_the_jobs_that_run_cargo_get_the_step_and_id_token_write() -> TestResult {
    for shape in SHAPES {
        let jobs = jobs(Some(&config(shape)))?;
        let with_step = ids(&jobs, |job| cluster_step(job).is_some());
        let with_token = ids(&jobs, |job| job["permissions"]["id-token"] == "write");
        let with_cargo = ids(&jobs, |job| steps(job).iter().any(runs_repository_code));
        let expected: BTreeSet<String> = if shape.is_empty() {
            ["rust"].map(str::to_owned).into()
        } else {
            ["rust-lint", "rust-test"].map(str::to_owned).into()
        };
        assert_eq!(with_step, expected, "{shape}");
        assert_eq!(with_token, expected, "{shape}");
        assert!(with_step.is_subset(&with_cargo), "{shape}");
        for id in with_cargo.difference(&with_step) {
            assert_eq!(shape, "shape = 'groups'\n");
            assert_eq!(id, "rust-test-default");
            assert!(jobs[id]["permissions"]["id-token"].is_null(), "{id}");
        }
        for id in &with_token {
            assert_eq!(jobs[id]["permissions"]["contents"], "read", "{id}");
        }
    }
    Ok(())
}

#[test]
fn the_step_sets_the_cluster_remote_and_only_writes_to_the_environment_file() -> TestResult {
    let step = the_step()?;
    let run = step["run"].as_str().ok_or("no run")?;
    for line in [
        "MBX_REMOTE_URL=https://mbx-cache.velnor-system.svc:8443",
        "MBX_REMOTE_NAMESPACE=$GITHUB_REPOSITORY",
        "MBX_REMOTE_OIDC_AUDIENCE=mbx-cache",
        "MBX_REMOTE_MODE=$MBX_MODE",
    ] {
        assert!(run.contains(&format!("\"{line}\"")), "{line} in {run}");
    }
    assert!(run.ends_with(" >> \"$GITHUB_ENV\""), "{run}");
    assert!(!run.contains("${{"), "{run}");
    assert_eq!(step["env"].as_object().map(|env| env.len()), Some(1));
    Ok(())
}

#[test]
fn the_mode_is_read_write_only_for_a_push_to_the_default_branch() -> TestResult {
    let step = the_step()?;
    let mode = step["env"]["MBX_MODE"].as_str().ok_or("no mode")?;
    let cases = [
        ("push", "refs/heads/main", "", "read-write"),
        ("push", "refs/heads/feature", "", "read-only"),
        ("push", "refs/tags/v1", "", "read-only"),
        ("pull_request", "refs/pull/1/merge", "owner/repo", "read-only"),
        ("schedule", "refs/heads/main", "", "read-only"),
        ("workflow_dispatch", "refs/heads/main", "", "read-only"),
        ("merge_group", "refs/heads/gh-readonly-queue/main/pr-1", "", "read-only"),
    ];
    for (event, git_ref, head, expected) in cases {
        let got = evaluate(mode, &context("self-hosted", event, git_ref, head))?;
        assert_eq!(got, Value::Str(expected.to_owned()), "{event} {git_ref}");
    }
    Ok(())
}

#[test]
fn the_step_runs_only_on_a_self_hosted_runner_for_an_allowed_event() -> TestResult {
    let step = the_step()?;
    let condition = step["if"].as_str().ok_or("no condition")?;
    let cases = [
        ("self-hosted", "push", "", true),
        ("self-hosted", "pull_request", "owner/repo", true),
        ("self-hosted", "merge_group", "", true),
        ("self-hosted", "schedule", "", true),
        ("self-hosted", "workflow_dispatch", "", true),
        ("self-hosted", "pull_request", "fork/repo", false),
        ("self-hosted", "pull_request_target", "owner/repo", false),
        ("self-hosted", "issue_comment", "owner/repo", false),
        ("self-hosted", "workflow_run", "", false),
        ("github-hosted", "push", "", false),
        ("github-hosted", "pull_request", "owner/repo", false),
    ];
    for (runner, event, head, expected) in cases {
        let got = evaluate(condition, &context(runner, event, "refs/heads/main", head))?;
        assert_eq!(got.truthy(), expected, "{runner} {event} head={head}");
    }
    Ok(())
}

#[test]
fn the_step_comes_before_every_step_that_runs_repository_code() -> TestResult {
    for shape in SHAPES {
        let jobs = jobs(Some(&config(shape)))?;
        let mut checked = 0;
        for (id, job) in jobs.as_object().ok_or("no jobs")? {
            let Some(at) = steps(job).iter().position(|step| step["name"] == STEP) else {
                continue;
            };
            checked += 1;
            let first_code = steps(job)
                .iter()
                .position(runs_repository_code)
                .ok_or("a job with the step runs no repository code")?;
            assert!(at < first_code, "{id}: step {at}, first code {first_code}");
        }
        assert_ne!(checked, 0, "{shape}");
    }
    Ok(())
}

#[test]
fn the_trust_boundary_exception_exists_only_with_the_cluster_key() -> TestResult {
    let plain = generated(None, FIRST)?;
    assert_eq!(write_job_violations(&plain)?, Vec::<String>::new());
    let jobs = jobs(Some(ON))?;
    let holders = ids(&jobs, |job| cluster_step(job).is_some());
    let found = write_job_violations(&generated(Some(ON), FIRST)?)?;
    assert!(!found.is_empty());
    for violation in &found {
        let (job, rest) = violation.split_once(": ").ok_or("no job id")?;
        assert!(holders.contains(job), "{violation}");
        assert!(violation.ends_with(WRITE_VIOLATION), "{violation}");
        assert!(rest.contains('"'), "{violation}");
    }
    Ok(())
}

#[test]
fn a_helper_older_than_the_value_refuses_it_and_still_accepts_the_other_value() -> TestResult {
    let error = generated(Some(ON), "0.1.128").expect_err("an old helper and cluster");
    assert!(
        matches!(
            error.downcast_ref::<GenerateError>(),
            Some(GenerateError::ConfigKeyHelperTooOld {
                key: "cache.mbx_remote",
                value: Some("cluster"),
                first: (0, 1, 129),
                ..
            })
        ),
        "{error:?}"
    );
    assert!(generated(Some(ON), FIRST).is_ok());
    let other = b"[cache]\nmbx_remote = \"github-actions\"\n";
    assert!(generated(Some(other), "0.1.128").is_ok());
    Ok(())
}

#[test]
fn cluster_conflicts_with_mbx_off_and_each_is_accepted_alone() -> TestResult {
    let both = b"[cache]\nmbx_remote = \"cluster\"\nmbx = false\n";
    let error = generated(Some(both), FIRST).expect_err("cluster with mbx off");
    assert!(
        matches!(
            error.downcast_ref::<GenerateError>(),
            Some(GenerateError::Detect(DetectError::Invalid {
                reason: Reason::MbxOffConflict("cache.mbx_remote"),
                ..
            }))
        ),
        "{error:?}"
    );
    assert!(generated(Some(b"[cache]\nmbx = false\n"), FIRST).is_ok());
    assert!(generated(Some(ON), FIRST).is_ok());
    Ok(())
}