// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use velnor_runner::exec::{
    AdapterRegistry, JobCancel, JobResult, JobRun, StdoutSink, StepResult, run_job,
};

use serde_json::json;

use crate::exec_builder::{job, parse, run, with};
use crate::exec_support::{Scratch, fixture_message};

async fn run_and_cancel_after_300ms(fixture: &str) -> Result<JobRun> {
    let scratch = Scratch::new()?;
    let message = fixture_message(fixture)?;
    let cancel = JobCancel::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        trigger.cancel();
    });
    let started = Instant::now();
    let run = tokio::time::timeout(
        Duration::from_secs(10),
        run_job(
            &message,
            &scratch.options(),
            &AdapterRegistry::empty(),
            &mut StdoutSink,
            cancel,
        ),
    )
    .await
    .context("a cancelled job stops its running step instead of waiting for it to end")?;
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "a cancelled job took {:?} to finish",
        started.elapsed()
    );
    Ok(run)
}

#[tokio::test]
async fn cancel_kills_step_and_runs_always_steps() -> Result<()> {
    let run = run_and_cancel_after_300ms("cancel").await?;
    assert_eq!(run.result, JobResult::Cancelled);
    assert_eq!(run.steps.len(), 2);
    assert_eq!(run.steps[0].outcome, StepResult::Cancelled);
    assert_eq!(run.steps[1].outcome, StepResult::Succeeded);
    Ok(())
}

#[tokio::test]
async fn cancel_during_the_last_step_cancels_the_job() -> Result<()> {
    let run = run_and_cancel_after_300ms("cancel-single").await?;
    assert_eq!(run.result, JobResult::Cancelled);
    assert_eq!(run.steps[0].outcome, StepResult::Cancelled);
    Ok(())
}

#[derive(Clone, Copy)]
enum Trigger {
    Cancel,
    Shutdown,
}

async fn run_triggered(
    steps: Vec<serde_json::Value>,
    triggers: &[(u64, Trigger)],
) -> Result<JobRun> {
    let scratch = Scratch::new()?;
    let message = parse(&job(steps))?;
    let cancel = JobCancel::new();
    let handle = cancel.clone();
    let schedule = triggers.to_vec();
    let started = tokio::time::Instant::now();
    tokio::spawn(async move {
        for (millis, trigger) in schedule {
            tokio::time::sleep_until(started + Duration::from_millis(millis)).await;
            match trigger {
                Trigger::Cancel => handle.cancel(),
                Trigger::Shutdown => handle.shutdown(),
            }
        }
    });
    tokio::time::timeout(
        Duration::from_secs(20),
        run_job(
            &message,
            &scratch.options(),
            &AdapterRegistry::empty(),
            &mut StdoutSink,
            cancel,
        ),
    )
    .await
    .context("the job stops its running step instead of waiting for it to end")
}

fn always(step: serde_json::Value) -> serde_json::Value {
    with(step, "Condition", json!("always()"))
}

#[tokio::test]
async fn a_shutdown_stops_the_running_step_skips_the_rest_and_fails_the_job() -> Result<()> {
    let run = run_triggered(
        vec![
            run("a", "sleep 60"),
            always(run("b", "echo cleanup")),
            always(run("c", "echo cleanup")),
        ],
        &[(300, Trigger::Shutdown)],
    )
    .await?;
    assert_eq!(run.result, JobResult::Failed);
    let outcomes: Vec<_> = run.steps.iter().map(|step| step.outcome).collect();
    assert_eq!(
        outcomes,
        [
            StepResult::Cancelled,
            StepResult::Skipped,
            StepResult::Skipped
        ]
    );
    Ok(())
}

#[tokio::test]
async fn a_shutdown_stops_a_step_whose_condition_survives_a_cancel() -> Result<()> {
    let run = run_triggered(
        vec![always(run("a", "sleep 60"))],
        &[(300, Trigger::Shutdown)],
    )
    .await?;
    assert_eq!(run.result, JobResult::Failed);
    assert_eq!(run.steps[0].outcome, StepResult::Cancelled);
    Ok(())
}

#[tokio::test]
async fn a_shutdown_after_a_cancel_keeps_the_job_canceled() -> Result<()> {
    let run = run_triggered(
        vec![run("a", "sleep 60"), always(run("b", "sleep 60"))],
        &[(300, Trigger::Cancel), (1500, Trigger::Shutdown)],
    )
    .await?;
    assert_eq!(run.result, JobResult::Cancelled);
    let outcomes: Vec<_> = run.steps.iter().map(|step| step.outcome).collect();
    assert_eq!(outcomes, [StepResult::Cancelled, StepResult::Cancelled]);
    Ok(())
}

#[tokio::test]
async fn a_shutdown_during_an_always_step_after_a_cancel_keeps_the_job_canceled() -> Result<()> {
    let run = run_triggered(
        vec![
            always(run("a", "sleep 60")),
            always(run("b", "echo cleanup")),
        ],
        &[(300, Trigger::Cancel), (1500, Trigger::Shutdown)],
    )
    .await?;
    assert_eq!(run.result, JobResult::Cancelled);
    let outcomes: Vec<_> = run.steps.iter().map(|step| step.outcome).collect();
    assert_eq!(outcomes, [StepResult::Cancelled, StepResult::Skipped]);
    Ok(())
}
