// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use velnor_runner::exec::{
    AdapterRegistry, JobCancel, JobResult, JobRun, StdoutSink, StepResult, run_job,
};

use crate::exec_builder::{job, parse, run, with};
use crate::exec_support::Scratch;
use crate::run_cli::until;

enum Beat {
    WaitFor(&'static str, PathBuf),
    Cancel,
    Shutdown,
}

fn marker(scratch: &Scratch, name: &str) -> PathBuf {
    scratch.work_dir().with_file_name(name)
}

fn first_step(scratch: &Scratch, name: &str) -> Value {
    run(
        name,
        &format!("touch {}; sleep 60", marker(scratch, "a.started").display()),
    )
}

fn started(scratch: &Scratch) -> Beat {
    Beat::WaitFor("the first step to start", marker(scratch, "a.started"))
}

async fn play(handle: &JobCancel, beats: Vec<Beat>) -> Result<()> {
    for beat in beats {
        match beat {
            Beat::WaitFor(what, file) => {
                until(what, || Ok(file.exists().then_some(()))).await?;
            }
            Beat::Cancel => handle.cancel(),
            Beat::Shutdown => handle.shutdown(),
        }
    }
    Ok(())
}

async fn run_with_beats(scratch: &Scratch, steps: Vec<Value>, beats: Vec<Beat>) -> Result<JobRun> {
    let message = parse(&job(steps))?;
    let cancel = JobCancel::new();
    let handle = cancel.clone();
    let player = tokio::spawn(async move {
        let played = play(&handle, beats).await;
        if played.is_err() {
            handle.shutdown();
        }
        played
    });
    let finished = tokio::time::timeout(
        Duration::from_secs(20),
        run_job(
            &message,
            &scratch.options(),
            &AdapterRegistry::empty(),
            &mut StdoutSink,
            cancel,
        ),
    )
    .await;
    player.await.context("the trigger task")??;
    finished.context("the job stops its running step instead of waiting for it to end")
}

fn always(step: Value) -> Value {
    with(step, "Condition", json!("always()"))
}

fn outcomes(run: &JobRun) -> Vec<StepResult> {
    run.steps.iter().map(|step| step.outcome).collect()
}

#[tokio::test]
async fn cancel_kills_step_and_runs_always_steps() -> Result<()> {
    let scratch = Scratch::new()?;
    let steps = vec![
        first_step(&scratch, "Long"),
        always(run("Cleanup", "echo cleanup")),
    ];
    let beats = vec![started(&scratch), Beat::Cancel];
    let run = run_with_beats(&scratch, steps, beats).await?;
    assert_eq!(run.result, JobResult::Cancelled);
    assert_eq!(
        outcomes(&run),
        [StepResult::Cancelled, StepResult::Succeeded]
    );
    Ok(())
}

#[tokio::test]
async fn cancel_during_the_last_step_cancels_the_job() -> Result<()> {
    let scratch = Scratch::new()?;
    let steps = vec![first_step(&scratch, "Long")];
    let beats = vec![started(&scratch), Beat::Cancel];
    let run = run_with_beats(&scratch, steps, beats).await?;
    assert_eq!(run.result, JobResult::Cancelled);
    assert_eq!(outcomes(&run), [StepResult::Cancelled]);
    Ok(())
}

#[tokio::test]
async fn a_shutdown_stops_a_step_that_would_survive_a_cancel_skips_the_rest_and_fails_the_job()
-> Result<()> {
    let scratch = Scratch::new()?;
    let steps = vec![
        always(first_step(&scratch, "a")),
        always(run("b", "echo cleanup")),
        always(run("c", "echo cleanup")),
    ];
    let beats = vec![started(&scratch), Beat::Shutdown];
    let run = run_with_beats(&scratch, steps, beats).await?;
    assert_eq!(run.result, JobResult::Failed);
    assert_eq!(
        outcomes(&run),
        [
            StepResult::Cancelled,
            StepResult::Skipped,
            StepResult::Skipped
        ]
    );
    Ok(())
}

#[tokio::test]
async fn a_cancel_after_a_shutdown_changes_nothing() -> Result<()> {
    let scratch = Scratch::new()?;
    let steps = vec![
        always(first_step(&scratch, "a")),
        always(run("b", "echo cleanup")),
        always(run("c", "echo cleanup")),
    ];
    let beats = vec![started(&scratch), Beat::Shutdown, Beat::Cancel];
    let run = run_with_beats(&scratch, steps, beats).await?;
    assert_eq!(run.result, JobResult::Failed);
    assert_eq!(
        outcomes(&run),
        [
            StepResult::Cancelled,
            StepResult::Skipped,
            StepResult::Skipped
        ]
    );
    Ok(())
}

#[tokio::test]
async fn a_shutdown_after_a_cancel_stops_the_step_that_survived_it_and_keeps_the_job_canceled()
-> Result<()> {
    let scratch = Scratch::new()?;
    let script = format!(
        "touch {}; sleep 1; touch {}; sleep 60",
        marker(&scratch, "a.started").display(),
        marker(&scratch, "a.survived").display()
    );
    let steps = vec![always(run("a", &script)), always(run("b", "echo cleanup"))];
    let beats = vec![
        started(&scratch),
        Beat::Cancel,
        Beat::WaitFor(
            "the always() step survived the cancel",
            marker(&scratch, "a.survived"),
        ),
        Beat::Shutdown,
    ];
    let run = run_with_beats(&scratch, steps, beats).await?;
    assert_eq!(run.result, JobResult::Cancelled);
    assert_eq!(outcomes(&run), [StepResult::Cancelled, StepResult::Skipped]);
    Ok(())
}

#[tokio::test]
async fn a_shutdown_does_not_evaluate_the_condition_of_the_step_it_stops() -> Result<()> {
    let scratch = Scratch::new()?;
    let step = with(
        first_step(&scratch, "a"),
        "Condition",
        json!("success() || fromJSON('not json')"),
    );
    let beats = vec![started(&scratch), Beat::Shutdown];
    let run = run_with_beats(&scratch, vec![step], beats).await?;
    assert_eq!(run.result, JobResult::Failed);
    assert_eq!(outcomes(&run), [StepResult::Cancelled]);
    assert!(
        run.annotations.iter().all(|note| !note
            .message
            .contains("failed to evaluate the step condition")),
        "{:?}",
        run.annotations
    );
    Ok(())
}
