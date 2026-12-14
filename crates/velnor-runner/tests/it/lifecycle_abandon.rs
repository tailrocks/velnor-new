// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use anyhow::Result;
use velnor_runner::exec::JobCancel;
use velnor_runner::lifecycle::{LifecycleError, LifecycleOutcome, Stage, StageHook};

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
async fn a_shutdown_before_the_preparation_preserves_an_unowned_temp_directory() -> Result<()> {
    let (scratch, outcome) = shutdown_at(Stage::Assigned).await?;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    assert!(
        scratch.work_dir().join("temp").join("old-file").exists(),
        "the unowned temp entry was removed"
    );
    Ok(())
}

#[tokio::test]
async fn a_shutdown_after_the_workspace_is_prepared_stops_before_the_logs_directory() -> Result<()>
{
    let (scratch, outcome) = shutdown_at(Stage::WorkspaceReady).await?;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    assert!(
        scratch.work_dir().join("temp").join("old-file").exists(),
        "the unowned temp entry was removed"
    );
    assert!(
        !scratch.work_dir().join("logs").exists(),
        "the preparation went on to the logs directory after the shutdown"
    );
    Ok(())
}

#[tokio::test]
async fn shutdown_cleanup_preserves_another_runs_temp_directory() -> Result<()> {
    let scratch = Scratch::new()?;
    let mock = MockGithub::start(fixture_job("hello", None)?, Behavior::default()).await?;
    let shutdown = JobCancel::new();
    let sibling = scratch.work_dir().join("temp").join("other-run");
    let marker = sibling.join("job-file");
    let hook_sibling = sibling.clone();
    let hook_marker = marker.clone();
    let hook_shutdown = shutdown.clone();
    let settings = Settings::new()
        .within(RUN_BUDGET)
        .at_stage(StageHook::new(move |reached| {
            if reached == Stage::Prepared {
                std::fs::create_dir_all(&hook_sibling)
                    .expect("create the other run's temp directory");
                std::fs::write(&hook_marker, b"active").expect("write the other run's job file");
                hook_shutdown.cancel();
            }
        }));
    let mut settings = settings;
    settings.shutdown = shutdown;

    let outcome = run_in(&mock, &scratch, settings).await??;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    assert_eq!(std::fs::read(&marker)?, b"active");
    let entries: Vec<_> = std::fs::read_dir(scratch.work_dir().join("temp"))?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<std::io::Result<_>>()?;
    assert_eq!(entries, [std::ffi::OsString::from("other-run")]);
    Ok(())
}

#[tokio::test]
async fn lifecycle_rejects_a_symlinked_temp_parent_without_touching_its_target() -> Result<()> {
    let scratch = Scratch::new()?;
    let work_dir = scratch.work_dir();
    std::fs::create_dir_all(&work_dir)?;
    let temp_root = work_dir.join("temp");
    let outside = work_dir.with_file_name("outside-temp");
    let marker = outside.join("marker");
    std::fs::create_dir_all(&outside)?;
    std::fs::write(&marker, b"outside")?;
    std::os::unix::fs::symlink(&outside, &temp_root)?;
    let mock = MockGithub::start(fixture_job("hello", None)?, Behavior::default()).await?;

    let outcome = run_in(&mock, &scratch, Settings::new().within(RUN_BUDGET)).await?;

    assert!(matches!(
        outcome,
        Err(LifecycleError::WorkDir { ref path, .. }) if path == &temp_root
    ));
    assert!(
        std::fs::symlink_metadata(&temp_root)?
            .file_type()
            .is_symlink()
    );
    assert_eq!(std::fs::read(&marker)?, b"outside");
    assert_eq!(std::fs::read_dir(&outside)?.count(), 1);
    Ok(())
}
