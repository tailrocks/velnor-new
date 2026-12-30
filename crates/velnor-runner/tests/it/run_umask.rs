// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use super::exec_support::Scratch;
use super::lifecycle_support::{fixture_job, job_replacing};
use super::run_cli::start_runner_with;
use super::support::mock_github::{Behavior, MockGithub};

const EXIT_BUDGET: Duration = Duration::from_secs(30);
const SCRIPT: &str = "echo hi > \"$RUNNER_TOOL_CACHE/said\"; { \
    find \"$RUNNER_TEMP\" \"$GITHUB_WORKSPACE\" \"$(dirname \"$(dirname \"$GITHUB_ENV\")\")\" -exec ls -ld {} +; \
    find \"$RUNNER_TOOL_CACHE/../..\" -type d -exec ls -ld {} +; \
    } > \"$RUNNER_TOOL_CACHE/modes\"";
const REPLACE_SCRIPT: &str = "d=\"$(dirname \"$(dirname \"$GITHUB_ENV\")\")/step_summary\"; mkdir -p \"$d\"; \
    ls -l \"$d/1.md\" >> \"$RUNNER_TOOL_CACHE/replaced\" 2>&1 || true; \
    for n in 1 2 3; do : > \"$d/$n.md\"; chmod 666 \"$d/$n.md\"; done; \
    echo hi >> \"$GITHUB_STEP_SUMMARY\"";

struct Written {
    said: String,
    modes: String,
    replaced: String,
}

fn read_or_empty(path: &std::path::Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

async fn run_job(job: Value, umask: &str) -> Result<Written> {
    let mock = MockGithub::start(job, Behavior::default()).await?;
    let scratch = Scratch::new()?;
    let cache = scratch.work_dir().join("hosted/nested/cache");
    let started = start_runner_with(
        &mock,
        &scratch,
        Some(umask),
        &[("RUNNER_TOOL_CACHE", &cache)],
    )?;

    let output = tokio::time::timeout(EXIT_BUDGET, started.child.wait_with_output())
        .await
        .context("the runner exited")??;

    ensure!(
        output.status.code() == Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(Written {
        said: read_or_empty(&cache.join("said")),
        modes: read_or_empty(&cache.join("modes")),
        replaced: read_or_empty(&cache.join("replaced")),
    })
}

fn assert_owner_bits(written: &Written, umask: &str) -> Result<()> {
    ensure!(written.said == "hi\n");
    let modes = &written.modes;
    let mut checked = 0;
    for line in modes.lines() {
        let owner = &line[1..4];
        let wanted = if line.starts_with('d') { "rwx" } else { "rw-" };
        ensure!(
            owner == wanted || owner == "rwx",
            "owner bits of {line:?} under umask {umask}"
        );
        checked += 1;
    }
    ensure!(checked > 5, "the job made too few entries: {modes}");
    Ok(())
}

async fn run_under(umask: &str) -> Result<()> {
    let job = fixture_job("hello", Some(SCRIPT))?;
    let written = run_job(job, umask).await?;
    assert_owner_bits(&written, umask)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_runs_to_completion_under_a_umask_that_clears_an_owner_execute_bit() -> Result<()> {
    run_under("0100").await
}

async fn run_step_under(umask: &str) -> Result<()> {
    let script = "printf hi > \"$RUNNER_TOOL_CACHE/said\"; \
        ls -ld \"$(dirname \"$GITHUB_ENV\")\" > \"$RUNNER_TOOL_CACHE/modes\"; \
        chmod 644 \"$RUNNER_TOOL_CACHE/modes\"";
    let job = fixture_job("hello", Some(script))?;
    let mock = MockGithub::start(job, Behavior::default()).await?;
    let scratch = Scratch::new()?;
    let cache = scratch.work_dir().join("hosted/nested/cache");
    let started = start_runner_with(
        &mock,
        &scratch,
        Some(umask),
        &[("RUNNER_TOOL_CACHE", &cache)],
    )?;

    let output = tokio::time::timeout(EXIT_BUDGET, started.child.wait_with_output())
        .await
        .context("the runner exited")??;

    ensure!(
        output.status.code() == Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let said = std::fs::metadata(cache.join("said")).context("the step did not run")?;
    ensure!(said.len() == 2, "the step did not run");
    let modes = read_or_empty(&cache.join("modes"));
    ensure!(
        modes.starts_with("drwx"),
        "the runner restored the command directory mode: {modes:?}"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_runs_to_completion_under_a_umask_that_clears_an_owner_read_bit() -> Result<()> {
    run_step_under("0400").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_runs_to_completion_under_a_umask_that_clears_owner_read_and_execute_bits()
-> Result<()> {
    run_step_under("0500").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_runs_to_completion_under_a_umask_that_clears_an_owner_write_bit() -> Result<()> {
    run_under("0200").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_runs_to_completion_under_the_common_umask() -> Result<()> {
    run_under("022").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_runner_file_a_step_made_world_writable_is_rewritten_private() -> Result<()> {
    let mut job = job_replacing("hello", Some(("echo hello", REPLACE_SCRIPT)))?;
    let steps = job["Steps"].as_array_mut().context("fixture steps")?;
    let mut step = steps.first().cloned().context("fixture step")?;
    step["Id"] = Value::from("00000000-0000-0000-0000-000000000002");
    step["Name"] = Value::from("__run_2");
    step["ContextName"] = Value::from("__run_2");
    steps.push(step);

    let written = run_job(job, "022").await?;

    let listing = &written.replaced;
    let modes: Vec<&str> = listing
        .lines()
        .filter(|line| line.starts_with('-'))
        .collect();
    ensure!(modes.len() == 1, "expected one listing of 1.md: {listing}");
    ensure!(
        modes[0].starts_with("-rw-------"),
        "the replaced summary file kept its mode: {listing}"
    );
    Ok(())
}
