// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::PathBuf;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use velnor_runner::exec::{AdapterRegistry, JobCancel, JobResult, JobRun, StepResult};

use crate::exec_builder::{execute, expression, job, literal, mapping, run, with};
use crate::exec_support::{Scratch, run_path_env};

const TEMPLATE_NAME: &str = "Deploy ${{ 'x' }}";

pub(crate) fn disabled(context: &str, display_name: &str) -> Value {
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

async fn run_message(message: Value) -> Result<JobRun> {
    let (finished, _) = execute(
        &message,
        &Scratch::new()?,
        &AdapterRegistry::empty(),
        JobCancel::new(),
    )
    .await?;
    Ok(finished)
}

async fn run_all(steps: Vec<Value>) -> Result<JobRun> {
    run_message(job(steps)).await
}

pub(crate) struct Opens {
    log: PathBuf,
    ran: PathBuf,
}

impl Opens {
    pub(crate) fn prepare(scratch: &Scratch) -> Result<Self> {
        let workspace = scratch.workspace();
        std::fs::create_dir_all(&workspace).context("create the workspace")?;
        std::fs::create_dir_all(scratch.work_dir()).context("create the log folder")?;
        for name in ["skipped.txt", "ran.txt"] {
            let file = workspace.join(name);
            std::fs::write(&file, b"data").context("write a marker file")?;
            ensure!(file.is_file(), "{} must exist", file.display());
        }
        Ok(Self {
            log: scratch.work_dir().join("opens.log"),
            ran: std::fs::canonicalize(&workspace)?.join("ran.txt"),
        })
    }

    pub(crate) fn variable(&self) -> String {
        self.log.to_string_lossy().into_owned()
    }

    pub(crate) fn assert_only_ran_was_opened(&self) -> Result<()> {
        let text = match std::fs::read_to_string(&self.log) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error).context("read the open log"),
        };
        let opened: BTreeSet<PathBuf> = text.lines().map(PathBuf::from).collect();
        assert_eq!(
            opened,
            BTreeSet::from([self.ran.clone()]),
            "the files the runner opened for hashFiles"
        );
        Ok(())
    }
}

fn hashing(step: Value, file: &str) -> Value {
    with(
        step,
        "Environment",
        mapping(&[("A", expression(&format!("hashFiles('{file}')")))]),
    )
}

#[tokio::test]
async fn a_disabled_step_is_recorded_without_evaluating_its_name_or_environment() -> Result<()> {
    let skipped = hashing(disabled("a", TEMPLATE_NAME), "**/*");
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
    let finished = run_message(message).await?;
    assert_eq!(finished.steps[0].name, "Deploy ***");
    Ok(())
}

#[tokio::test]
async fn a_disabled_last_step_does_not_change_github_action_for_job_outputs() -> Result<()> {
    let mut message = job(vec![run("a", "echo ran"), disabled("b", "Deploy")]);
    message["JobOutputs"] = mapping(&[("act", expression("github.action"))]);
    let finished = run_message(message).await?;
    assert_eq!(finished.steps[1].outcome, StepResult::Skipped);
    assert_eq!(finished.outputs.get("act").map(String::as_str), Some("a"));
    Ok(())
}

#[test]
fn a_disabled_step_does_not_walk_the_workspace_for_its_environment() -> Result<()> {
    let scratch = Scratch::new()?;
    let opens = Opens::prepare(&scratch)?;
    let skipped = hashing(disabled("a", "Deploy"), "skipped.txt");
    let twin = hashing(run("t", "echo ran"), "ran.txt");
    let path = scratch.workspace().with_file_name("job.json");
    std::fs::write(
        &path,
        serde_json::to_vec(&job(vec![skipped, twin, run("b", "echo ran")]))?,
    )?;

    let ran = run_path_env(
        &path,
        &scratch,
        &[("VELNOR_TEST_RECORD_OPENS", &opens.variable())],
        None,
    )?;

    assert_eq!(ran.code, Some(0), "{}", ran.stdout);
    for line in ["step 1 skipped", "step 2 succeeded", "step 3 succeeded"] {
        assert!(ran.stdout.contains(line), "{line}: {}", ran.stdout);
    }
    opens.assert_only_ran_was_opened()
}
