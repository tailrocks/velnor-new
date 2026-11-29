// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use anyhow::Result;
use velnor_runner::exec::JobCancel;
use velnor_runner::lifecycle::{LifecycleOutcome, Stage, StageHook};

use super::exec_support::Scratch;
use super::lifecycle_cancel::{assert_stopped_at_the_deadline, hanging_cleanup, step_started_file};
use super::lifecycle_support::{RUN_BUDGET, Settings, fixture_job, run_in, run_until};
use super::support::mock_github::{Behavior, MockGithub, RESULTS_STEPS_UPDATE, StepStatus};

const REPORT_BUDGET: Duration = Duration::from_secs(2);
const LATE_WINDOW: Duration = Duration::from_secs(3);

#[tokio::test]
async fn lifecycle_sends_no_step_update_after_the_completion_of_an_abandoned_job() -> Result<()> {
    let scratch = Scratch::new()?;
    let behavior = Behavior {
        status: StepStatus::Stalls,
        ..Behavior::default()
    };
    let mock = MockGithub::start(hanging_cleanup(&scratch)?, behavior).await?;
    let settings = Settings::new()
        .killing_after_cancel_floor(Duration::from_secs(16))
        .reporting_within(REPORT_BUDGET)
        .renewing_every(Duration::from_secs(60))
        .within(RUN_BUDGET);
    let started = step_started_file(&scratch);

    let outcome = run_until(&mock, &scratch, settings, "the step to start", || {
        Ok(started.exists())
    })
    .await??;
    tokio::time::sleep(LATE_WINDOW).await;

    assert_stopped_at_the_deadline(&mock, &scratch, outcome)?;
    let completed = mock
        .server
        .only_request("POST", "/run/completejob")?
        .arrived();
    let updates = mock.requests_to("POST", RESULTS_STEPS_UPDATE)?;
    let late = updates
        .iter()
        .filter(|update| update.arrived() > completed)
        .count();
    assert!(!updates.is_empty(), "the job reported no step at all");
    assert_eq!(late, 0, "step updates arrived after the completion");
    Ok(())
}

async fn shutdown_at(stage: Stage) -> Result<(Scratch, LifecycleOutcome)> {
    let scratch = Scratch::new()?;
    let temp = scratch.work_dir().join("temp");
    std::fs::create_dir_all(&temp)?;
    std::fs::write(temp.join("old-file"), b"stale")?;
    let mock = MockGithub::start(fixture_job("hello", None)?, Behavior::default()).await?;
    let shutdown = JobCancel::new();
    let mut settings = Settings::new().within(RUN_BUDGET);
    settings.shutdown = shutdown.clone();
    let settings = settings.at_stage(StageHook::new(move |reached| {
        if reached == stage {
            shutdown.cancel();
        }
    }));

    let outcome = run_in(&mock, &scratch, settings).await??;
    Ok((scratch, outcome))
}

#[tokio::test]
async fn a_shutdown_before_the_preparation_removes_the_stale_temp_directory() -> Result<()> {
    let (scratch, outcome) = shutdown_at(Stage::Assigned).await?;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    assert!(
        !scratch.work_dir().join("temp").exists(),
        "the stale temp directory survived"
    );
    Ok(())
}

#[tokio::test]
async fn a_shutdown_after_the_workspace_is_prepared_stops_before_the_logs_directory() -> Result<()>
{
    let (scratch, outcome) = shutdown_at(Stage::WorkspaceReady).await?;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    assert!(
        !scratch.work_dir().join("temp").exists(),
        "the temp directory survived"
    );
    assert!(
        !scratch.work_dir().join("logs").exists(),
        "the preparation went on to the logs directory after the shutdown"
    );
    Ok(())
}
