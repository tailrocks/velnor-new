// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use anyhow::{Context, Result};
use velnor_runner::exec::JobResult;
use velnor_runner::lifecycle::LifecycleOutcome;
use velnor_runner::started::Started;

use super::exec_support::Scratch;
use super::lifecycle_support::{Settings, fixture_job, run_in};
use super::support::mock_github::{Behavior, MockGithub};

#[tokio::test]
async fn lifecycle_announces_the_start_before_the_first_step_runs() -> Result<()> {
    let scratch = Scratch::new()?;
    let announced = scratch.write("announced", b"")?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&announced)
        .context("open the announcement file")?;
    let check = format!("test -s {}", announced.display());
    let mock = MockGithub::start(fixture_job("hello", Some(&check))?, Behavior::default()).await?;
    let settings = Settings::new()
        .renewing_every(Duration::from_millis(200))
        .announcing_the_start_to(Started::to(file));

    let outcome = run_in(&mock, &scratch, settings).await??;

    assert_eq!(outcome, LifecycleOutcome::Completed(JobResult::Succeeded));
    assert_eq!(std::fs::read(&announced)?, b"1");
    Ok(())
}
