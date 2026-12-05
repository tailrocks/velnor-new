// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use velnor_runner::exec::{AdapterRegistry, JobCancel, JobResult, StepResult};

use crate::exec_builder::{execute, expression, job, literal, mapping, run, with};
use crate::exec_support::Scratch;

const TEMPLATE_NAME: &str = "Deploy ${{ 'x' }}";
const BOUND: Duration = Duration::from_secs(10);
const SPARSE_BYTES: u64 = 64 << 30;

fn disabled(context: &str, display_name: &str) -> Value {
    with(
        with(
            run(context, "echo never"),
            "DisplayNameToken",
            literal(display_name),
        ),
        "Enabled",
        json!(false),
    )
}

async fn run_all(steps: Vec<Value>) -> Result<velnor_runner::exec::JobRun> {
    let (finished, _) = execute(
        &job(steps),
        &Scratch::new()?,
        &AdapterRegistry::empty(),
        JobCancel::new(),
    )
    .await?;
    Ok(finished)
}

#[tokio::test]
async fn a_disabled_step_is_recorded_without_evaluating_its_name_or_environment() -> Result<()> {
    let skipped = with(
        disabled("a", TEMPLATE_NAME),
        "Environment",
        mapping(&[("A", expression("hashFiles('**/*')"))]),
    );
    let twin = with(
        run("t", "echo ran"),
        "DisplayNameToken",
        literal(TEMPLATE_NAME),
    );
    let finished = run_all(vec![skipped, twin, run("b", "echo ran")]).await?;
    assert_eq!(finished.result, JobResult::Succeeded);
    assert_eq!(finished.steps[0].name, "Run echo never");
    assert_eq!(finished.steps[0].context_id.as_deref(), Some("a"));
    assert_eq!(finished.steps[0].outcome, StepResult::Skipped);
    assert_eq!(finished.steps[0].conclusion, StepResult::Skipped);
    assert_eq!(finished.steps[1].name, "Deploy x");
    assert_eq!(finished.steps[1].outcome, StepResult::Succeeded);
    assert_eq!(finished.steps[2].outcome, StepResult::Succeeded);
    Ok(())
}

#[tokio::test]
async fn a_disabled_step_keeps_a_literal_display_name() -> Result<()> {
    let finished = run_all(vec![disabled("a", "Deploy"), run("b", "echo ran")]).await?;
    assert_eq!(finished.steps[0].name, "Deploy");
    assert_eq!(finished.steps[0].outcome, StepResult::Skipped);
    assert_eq!(finished.steps[1].outcome, StepResult::Succeeded);
    Ok(())
}

#[tokio::test]
async fn a_disabled_step_name_is_masked() -> Result<()> {
    const SECRET: &str = "s3cr3t-Value-12345";
    let mut message = job(vec![disabled("a", &format!("Deploy {SECRET}"))]);
    message["Variables"] = json!({"MY_SECRET": {"Value": SECRET, "IsSecret": true}});
    let (finished, _) = execute(
        &message,
        &Scratch::new()?,
        &AdapterRegistry::empty(),
        JobCancel::new(),
    )
    .await?;
    assert_eq!(finished.steps[0].name, "Deploy ***");
    Ok(())
}

#[tokio::test]
async fn a_disabled_last_step_does_not_change_github_action_for_job_outputs() -> Result<()> {
    let mut message = job(vec![run("a", "echo ran"), disabled("b", "Deploy")]);
    message["JobOutputs"] = mapping(&[("act", expression("github.action"))]);
    let (finished, _) = execute(
        &message,
        &Scratch::new()?,
        &AdapterRegistry::empty(),
        JobCancel::new(),
    )
    .await?;
    assert_eq!(finished.steps[1].outcome, StepResult::Skipped);
    assert_eq!(finished.outputs.get("act").map(String::as_str), Some("a"));
    Ok(())
}

#[tokio::test]
async fn a_disabled_step_does_not_hash_files_for_its_environment() -> Result<()> {
    let scratch = Scratch::new()?;
    std::fs::create_dir_all(scratch.workspace()).context("create the workspace")?;
    std::fs::File::create(scratch.workspace().join("big.bin"))
        .and_then(|file| file.set_len(SPARSE_BYTES))
        .context("create the large sparse file")?;
    let skipped = with(
        disabled("a", "Deploy"),
        "Environment",
        mapping(&[("A", expression("hashFiles('big.bin')"))]),
    );
    let message = job(vec![skipped, run("b", "echo ran")]);
    let (finished, _) = tokio::time::timeout(
        BOUND,
        execute(
            &message,
            &scratch,
            &AdapterRegistry::empty(),
            JobCancel::new(),
        ),
    )
    .await
    .context("the job finishes before the hashFiles walk could")??;
    assert_eq!(finished.steps[0].outcome, StepResult::Skipped);
    assert_eq!(finished.steps[1].outcome, StepResult::Succeeded);
    Ok(())
}
