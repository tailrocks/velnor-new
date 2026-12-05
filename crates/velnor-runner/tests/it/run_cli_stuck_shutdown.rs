// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, ensure};
use rustix::process::Signal;
use serde_json::Value;

use super::artifact_support::fixture;
use super::exec_builder::run;
use super::exec_support::Scratch;
use super::run_cli::{signal_and_wait, start_runner_with, until};
use super::support::mock_github::{Behavior, MockGithub};

fn seeded_upload(from: &Path) -> Result<Value> {
    let body = std::fs::read_to_string(from).context("read the fixture")?;
    let mut job: Value = serde_json::from_str(&body)?;
    let steps = job["Steps"]
        .as_array_mut()
        .context("the fixture has steps")?;
    steps.insert(0, run("seed", "echo payload > ci-metrics.json"));
    Ok(job)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_cli_sigterm_with_a_stuck_native_worker_completes_the_job_as_failed() -> Result<()> {
    let job = seeded_upload(&fixture("artifact_upload"))?;
    let mock = MockGithub::start(job, Behavior::default()).await?;
    let scratch = Scratch::new()?;
    std::fs::create_dir_all(scratch.work_dir())?;
    let gate = scratch.work_dir().join("gate");
    ensure!(Command::new("mkfifo").arg(&gate).status()?.success());
    let mut reached = gate.clone().into_os_string();
    reached.push(".reached");
    let reached = std::path::PathBuf::from(reached);
    let started = start_runner_with(
        &mock,
        &scratch,
        None,
        &[
            ("VELNOR_CANCEL_GRACE_MS", Path::new("200")),
            ("VELNOR_TEST_BLOCK_BEFORE_OPEN", gate.as_path()),
        ],
    )?;
    until("the upload worker to block", || {
        Ok(reached.exists().then_some(()))
    })
    .await?;

    let output = signal_and_wait(started, Signal::TERM).await?;

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let complete = mock.complete_request()?;
    assert_eq!(complete["conclusion"], "failed", "{complete}");
    Ok(())
}
