// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::pipeline::{pin_helper, view, workflow};
use crate::yaml_tree::document;

const ON: &[u8] = b"[cache]\nmbx_remote = \"cluster\"\n";
const STEP: &str = "Use the cluster mbx cache";

fn jobs(config: Option<&[u8]>, helper: &str) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let mut repo = view(&["Cargo.toml"], config)?;
    pin_helper(&mut repo, helper)?;
    Ok(document(&workflow(&repo)?)?["jobs"].clone())
}

fn cluster_step(job: &serde_json::Value) -> Option<&serde_json::Value> {
    job["steps"]
        .as_array()?
        .iter()
        .find(|step| step["name"] == STEP)
}

#[test]
fn the_cluster_cache_is_off_unless_opted_in() -> TestResult {
    let plain = workflow(&view(&["Cargo.toml"], None)?)?;
    assert!(!plain.contains("MBX_REMOTE"));
    assert!(!plain.contains("id-token"));
    Ok(())
}

#[test]
fn only_jobs_that_compile_get_the_step_and_id_token_write() -> TestResult {
    let jobs = jobs(Some(ON), "0.1.129")?;
    let (mut with, mut without) = (0, 0);
    for (id, job) in jobs.as_object().ok_or("no jobs")? {
        let token = job["permissions"]["id-token"] == "write";
        assert_eq!(cluster_step(job).is_some(), token, "{id}");
        if token {
            with += 1;
            assert_eq!(job["permissions"]["contents"], "read", "{id}");
        } else {
            without += 1;
        }
    }
    assert!(with > 0 && without > 0);
    Ok(())
}

#[test]
fn the_step_sets_the_remote_and_writes_only_on_a_default_branch_push() -> TestResult {
    let jobs = jobs(Some(ON), "0.1.129")?;
    let step = jobs
        .as_object()
        .ok_or("no jobs")?
        .values()
        .find_map(cluster_step)
        .ok_or("no cluster step")?;
    let run = step["run"].as_str().ok_or("no run")?;
    assert!(!run.contains("${{"), "{run}");
    for name in ["URL", "NAMESPACE", "OIDC_AUDIENCE", "MODE"] {
        assert!(run.contains(&format!("MBX_REMOTE_{name}=")), "{run}");
    }
    let mode = step["env"]["MBX_MODE"].as_str().ok_or("no mode")?;
    assert_eq!(
        mode,
        "${{ github.event_name == 'push' && github.ref == format('refs/heads/{0}', github.event.repository.default_branch) && 'read-write' || 'read-only' }}"
    );
    let condition = step["if"].as_str().ok_or("no condition")?;
    assert!(condition.contains("runner.environment == 'self-hosted'"), "{condition}");
    assert!(condition.contains("head.repo.full_name == github.repository"), "{condition}");
    Ok(())
}

#[test]
fn the_step_runs_before_any_repository_code() -> TestResult {
    let jobs = jobs(Some(ON), "0.1.129")?;
    for (id, job) in jobs.as_object().ok_or("no jobs")? {
        let Some(at) = job["steps"]
            .as_array()
            .and_then(|steps| steps.iter().position(|step| step["name"] == STEP))
        else {
            continue;
        };
        assert!(
            job["steps"].as_array().ok_or("no steps")?[..at]
                .iter()
                .all(|step| step["run"].as_str().is_none_or(|run| !run.contains(" run -- "))),
            "{id}"
        );
    }
    Ok(())
}

#[test]
fn a_helper_older_than_the_value_refuses_it() -> TestResult {
    let mut repo = view(&["Cargo.toml"], Some(ON))?;
    pin_helper(&mut repo, "0.1.128")?;
    let error = workflow(&repo).expect_err("an old helper and cluster");
    assert!(error.to_string().contains("0.1.129"), "{error}");
    Ok(())
}

#[test]
fn cluster_conflicts_with_mbx_off() -> TestResult {
    let mut repo = view(&["Cargo.toml"], Some(b"[cache]\nmbx_remote = \"cluster\"\nmbx = false\n"))?;
    pin_helper(&mut repo, "0.1.129")?;
    assert!(workflow(&repo).is_err());
    Ok(())
}
