// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use anyhow::{Context, Result, ensure};

use super::exec_support::Scratch;
use super::lifecycle_support::fixture_job;
use super::run_cli::start_runner_with;
use super::support::mock_github::{Behavior, MockGithub};

const EXIT_BUDGET: Duration = Duration::from_secs(30);
const SCRIPT: &str = "echo hi > \"$RUNNER_TOOL_CACHE/said\"; \
    find \"$RUNNER_TEMP\" \"$GITHUB_WORKSPACE\" -exec ls -ld {} + > \"$RUNNER_TOOL_CACHE/modes\"";

async fn run_under(umask: &str) -> Result<()> {
    let mock = MockGithub::start(fixture_job("hello", Some(SCRIPT))?, Behavior::default()).await?;
    let scratch = Scratch::new()?;
    let cache = scratch.work_dir().join("hosted");
    std::fs::create_dir_all(&cache)?;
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
    ensure!(std::fs::read_to_string(cache.join("said"))? == "hi\n");
    let modes = std::fs::read_to_string(cache.join("modes"))?;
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
    ensure!(checked > 3, "the job made too few entries: {modes}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_runs_to_completion_under_a_umask_that_clears_an_owner_bit() -> Result<()> {
    run_under("0100").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_runs_to_completion_under_the_common_umask() -> Result<()> {
    run_under("022").await
}
