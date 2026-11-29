// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use velnor_runner::exec::{
    AdapterRegistry, JobCancel, JobResult, JobRun, StdoutSink, StepResult, run_job,
};

use crate::exec_builder::{job, parse, run, with};
use crate::exec_support::Scratch;
use crate::run_cli::until;

#[derive(Clone, Copy)]
enum Trigger {
    Cancel,
    Shutdown,
}

fn started_file(scratch: &Scratch) -> std::path::PathBuf {
    scratch.work_dir().with_file_name("a.started")
}

fn first_step(scratch: &Scratch, name: &str) -> Value {
    run(
        name,
        &format!("touch {}; sleep 60", started_file(scratch).display()),
    )
}

async fn run_triggered_once_started(
    scratch: &Scratch,
    steps: Vec<Value>,
    trigger: Trigger,
) -> Result<JobRun> {
    let message = parse(&job(steps))?;
    let cancel = JobCancel::new();
    let handle = cancel.clone();
    let started = started_file(scratch);
    tokio::spawn(async move {
        if until("the first step to start", || {
            Ok(started.exists().then_some(()))
        })
        .await
        .is_ok()
        {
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

fn always(step: Value) -> Value {
    with(step, "Condition", json!("always()"))
}

#[tokio::test]
async fn cancel_kills_step_and_runs_always_steps() -> Result<()> {
    let scratch = Scratch::new()?;
    let steps = vec![
        first_step(&scratch, "Long"),
        always(run("Cleanup", "echo cleanup")),
    ];
    let run = run_triggered_once_started(&scratch, steps, Trigger::Cancel).await?;
    assert_eq!(run.result, JobResult::Cancelled);
    assert_eq!(run.steps.len(), 2);
    assert_eq!(run.steps[0].outcome, StepResult::Cancelled);
    assert_eq!(run.steps[1].outcome, StepResult::Succeeded);
    Ok(())
}

#[tokio::test]
async fn cancel_during_the_last_step_cancels_the_job() -> Result<()> {
    let scratch = Scratch::new()?;
    let steps = vec![first_step(&scratch, "Long")];
    let run = run_triggered_once_started(&scratch, steps, Trigger::Cancel).await?;
    assert_eq!(run.result, JobResult::Cancelled);
    assert_eq!(run.steps[0].outcome, StepResult::Cancelled);
    Ok(())
}

#[tokio::test]
async fn a_shutdown_stops_a_step_that_survives_a_cancel_skips_the_rest_and_fails_the_job()
-> Result<()> {
    let scratch = Scratch::new()?;
    let steps = vec![
        always(first_step(&scratch, "a")),
        always(run("b", "echo cleanup")),
        always(run("c", "echo cleanup")),
    ];
    let run = run_triggered_once_started(&scratch, steps, Trigger::Shutdown).await?;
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
