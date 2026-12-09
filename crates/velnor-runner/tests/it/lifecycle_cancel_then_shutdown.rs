// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use anyhow::Result;
use velnor_runner::exec::{JobCancel, JobResult};
use velnor_runner::lifecycle::LifecycleOutcome;

use super::exec_builder::{assert_gone, pid_from};
use super::exec_support::Scratch;
use super::lifecycle_cancel::{hanging_cleanup, step_started_file};
use super::lifecycle_support::{RUN_BUDGET, Settings, run_in};
use super::run_cli::until;
use super::support::mock_github::{Behavior, MockGithub};

const FLOOR: Duration = Duration::from_secs(25);

#[tokio::test]
async fn a_shutdown_after_a_cancel_stops_the_cleanup_step_and_keeps_the_job_canceled() -> Result<()>
{
    let scratch = Scratch::new()?;
    let mock = MockGithub::start(hanging_cleanup(&scratch)?, Behavior::default()).await?;
    let signal = JobCancel::new();
    let mut settings = Settings::new()
        .killing_after_cancel_floor(FLOOR)
        .renewing_every(Duration::from_secs(60))
        .within(RUN_BUDGET);
    settings.shutdown = signal.clone();
    let started = step_started_file(&scratch);
    let pid_file = scratch.work_dir().with_file_name("cleanup.pid");
    let trigger = async {
        until("the step to start", || Ok(started.exists().then_some(()))).await?;
        signal.cancel();
        until("the cleanup to start", || {
            Ok(pid_file.exists().then_some(()))
        })
        .await?;
        signal.shutdown();
        anyhow::Ok(())
    };
    let begun = Instant::now();
    let (outcome, triggered) = tokio::join!(run_in(&mock, &scratch, settings), trigger);
    triggered?;
    assert_eq!(outcome??, LifecycleOutcome::Completed(JobResult::Cancelled));
    let complete = mock.complete_request()?;
    let deadline_notes: Vec<_> = complete["annotations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|note| {
            note["message"]
                .as_str()
                .is_some_and(|text| text.contains("cancellation timeout"))
        })
        .collect();
    assert!(
        deadline_notes.is_empty(),
        "the cleanup step ran until the cancel deadline: {deadline_notes:?} after {:?}",
        begun.elapsed()
    );
    assert_gone(pid_from(&pid_file)?)
}
