// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::{Value, json};
use velnor_runner::exec::{AdapterRegistry, JobCancel, JobResult, LogSink, StepResult, run_job};

use crate::exec_builder::{
    binary, bounded, execute, expression, finished, job, literal, mapping, parse, run, run_message,
    step, with, write_job,
};
use crate::exec_support::Scratch;

fn with_shell(mut step: Value, shell: &Value) -> Value {
    if let Some(entries) = step["Inputs"]["map"].as_array_mut() {
        entries.push(json!({"key": literal("shell"), "value": shell}));
    }
    step
}

fn has_prefix_line(ran: &crate::exec_support::Ran, prefix: &str) -> bool {
    ran.stdout.lines().any(|line| line.starts_with(prefix))
}

struct CancelOnStart(JobCancel);

impl LogSink for CancelOnStart {
    fn step_started(&mut self, _number: u32, _name: &str) {
        self.0.cancel();
    }

    fn line(&mut self, _number: u32, _text: &str) {}

    fn step_finished(&mut self, _number: u32, _result: StepResult) {}

    fn job_finished(&mut self, _run: &velnor_runner::exec::JobRun) {}
}

#[tokio::test]
async fn a_cancel_during_step_startup_still_cancels_the_step() -> Result<()> {
    let scratch = Scratch::new()?;
    let cancel = JobCancel::new();
    let mut sink = CancelOnStart(cancel.clone());
    let started = Instant::now();
    let run = tokio::time::timeout(
        Duration::from_secs(60),
        run_job(
            &parse(&job(vec![run("a", "sleep 20")]))?,
            &scratch.options(),
            &AdapterRegistry::empty(),
            &mut sink,
            cancel,
        ),
    )
    .await
    .context("run_job returns")?;
    assert!(started.elapsed() < Duration::from_secs(15));
    assert_eq!(run.result, JobResult::Cancelled);
    assert_eq!(run.steps[0].outcome, StepResult::Cancelled);
    Ok(())
}

#[test]
fn quoted_custom_shell_arguments_stay_one_argument() -> Result<()> {
    let scratch = Scratch::new()?;
    let message = job(vec![with_shell(
        run("a", "echo from-script"),
        &literal("bash -c \"source {0}\""),
    )]);
    let ran = run_message(&scratch, &message)?;
    assert!(ran.has_line("from-script"), "{}", ran.stdout);
    assert_eq!(ran.code, Some(0));
    Ok(())
}

#[test]
fn github_action_is_the_step_name_and_the_event_file_is_fresh_for_each_step() -> Result<()> {
    let scratch = Scratch::new()?;
    let named = |step: Value, name: &str| {
        with(
            with(
                with(step, "Name", json!(name)),
                "ContextName",
                json!("ctx-id"),
            ),
            "DisplayNameToken",
            literal("display-text"),
        )
    };
    let mut message = job(vec![
        named(
            run(
                "first",
                "echo \"action=$GITHUB_ACTION\"\necho mutated > \"$GITHUB_EVENT_PATH\"",
            ),
            "first-name",
        ),
        named(
            step(
                "second",
                expression(
                    "format('echo \"action={0} env=$GITHUB_ACTION\"; cat \"$GITHUB_EVENT_PATH\"', github.action)",
                ),
            ),
            "second-name",
        ),
    ]);
    message["ContextData"] = json!({"github": {"t": 2, "d": [{"k": "event", "v": {"t": 2, "d": [{"k": "x", "v": "1"}]}}]}});
    let ran = run_message(&scratch, &message)?;
    assert!(ran.has_line("action=first-name"), "{}", ran.stdout);
    assert!(
        ran.has_line("action=second-name env=second-name"),
        "{}",
        ran.stdout
    );
    assert!(ran.has_line("{\"x\":\"1\"}"), "{}", ran.stdout);
    Ok(())
}

#[tokio::test]
async fn continue_on_error_sees_the_step_environment() -> Result<()> {
    let failing = with(
        with(
            run("a", "exit 1"),
            "Environment",
            mapping(&[("ALLOW", literal("1"))]),
        ),
        "ContinueOnError",
        expression("env.ALLOW == '1'"),
    );
    let (run, _) = execute(
        &job(vec![failing]),
        &Scratch::new()?,
        &AdapterRegistry::empty(),
        JobCancel::new(),
    )
    .await?;
    assert_eq!(run.result, JobResult::Succeeded);
    assert_eq!(run.steps[0].outcome, StepResult::Failed);
    assert_eq!(run.steps[0].conclusion, StepResult::Succeeded);
    Ok(())
}

#[tokio::test]
async fn continue_on_error_sees_what_the_step_wrote_to_github_env() -> Result<()> {
    let allowing = |context: &str| {
        with(
            run(context, "echo ALLOW=1 >> \"$GITHUB_ENV\"\nexit 1"),
            "ContinueOnError",
            expression("env.ALLOW == '1'"),
        )
    };
    let overridden = with(
        allowing("b"),
        "Environment",
        mapping(&[("ALLOW", literal("0"))]),
    );
    let (run, _) = execute(
        &job(vec![allowing("a"), overridden]),
        &Scratch::new()?,
        &AdapterRegistry::empty(),
        JobCancel::new(),
    )
    .await?;
    assert_eq!(run.result, JobResult::Succeeded);
    for record in &run.steps {
        assert_eq!(record.outcome, StepResult::Failed, "{}", record.name);
        assert_eq!(record.conclusion, StepResult::Succeeded, "{}", record.name);
    }
    Ok(())
}

#[tokio::test]
async fn a_continue_on_error_expression_that_fails_is_reported_when_the_step_fails() -> Result<()> {
    let broken = |script: &str| {
        with(
            run("a", script),
            "ContinueOnError",
            expression("matrix.ALLOW"),
        )
    };
    let (failed, _) = execute(
        &job(vec![broken("exit 1")]),
        &Scratch::new()?,
        &AdapterRegistry::empty(),
        JobCancel::new(),
    )
    .await?;
    assert_eq!(failed.result, JobResult::Failed);
    let messages: Vec<&str> = failed
        .annotations
        .iter()
        .map(|annotation| annotation.message.as_str())
        .collect();
    assert!(
        messages.contains(&"unsupported expression context matrix"),
        "{messages:?}"
    );
    let (passed, _) = execute(
        &job(vec![broken("true")]),
        &Scratch::new()?,
        &AdapterRegistry::empty(),
        JobCancel::new(),
    )
    .await?;
    assert_eq!(passed.result, JobResult::Succeeded);
    assert!(passed.annotations.is_empty(), "{:?}", passed.annotations);
    Ok(())
}

#[test]
fn background_steps_are_rejected_before_any_step_runs() -> Result<()> {
    let scratch = Scratch::new()?;
    let message = job(vec![
        run("a", "echo side-effect"),
        with(run("b", "echo background"), "Background", json!(true)),
    ]);
    let ran = run_message(&scratch, &message)?;
    assert!(
        ran.has_line("unsupported: background step"),
        "{}",
        ran.stdout
    );
    assert!(!has_prefix_line(&ran, "step "), "{}", ran.stdout);
    assert!(!ran.stdout.contains("side-effect"));
    assert_eq!(ran.code, Some(1));
    Ok(())
}

#[test]
fn a_shell_chosen_by_the_environment_is_checked_when_its_step_runs() -> Result<()> {
    let scratch = Scratch::new()?;
    let chosen = with(
        with_shell(run("b", "echo hi"), &expression("env.SH")),
        "Environment",
        mapping(&[("SH", literal("pwsh"))]),
    );
    let ran = run_message(&scratch, &job(vec![run("a", "echo side-effect"), chosen]))?;
    assert!(ran.has_line("side-effect"), "{}", ran.stdout);
    assert!(ran.has_line("unsupported: shell pwsh"), "{}", ran.stdout);
    assert!(ran.has_line("step 2 failed"), "{}", ran.stdout);
    assert!(!ran.has_line("hi"), "{}", ran.stdout);
    assert_eq!(ran.code, Some(1));

    let unresolved = with_shell(run("c", "echo hi"), &expression("matrix.X"));
    let ran = run_message(&scratch, &job(vec![unresolved]))?;
    assert!(
        ran.has_line("unsupported expression context matrix"),
        "{}",
        ran.stdout
    );
    assert!(ran.has_line("step 1 failed"), "{}", ran.stdout);
    assert!(!ran.has_line("hi"), "{}", ran.stdout);
    Ok(())
}

#[test]
fn oidc_request_variables_reach_script_steps_and_stay_masked() -> Result<()> {
    let scratch = Scratch::new()?;
    let mut message = job(vec![run(
        "a",
        "echo \"url=$ACTIONS_ID_TOKEN_REQUEST_URL\"\necho \"token=$ACTIONS_ID_TOKEN_REQUEST_TOKEN\"",
    )]);
    message["Resources"] = json!({"Endpoints": [{
        "Name": "SystemVssConnection",
        "Url": "https://pipelines.example/",
        "Data": {"GenerateIdTokenUrl": "https://oidc.example/token"},
        "Authorization": {"Scheme": "OAuth", "Parameters": {"AccessToken": "tok-oidc-9"}}
    }]});
    let ran = run_message(&scratch, &message)?;
    assert!(
        ran.has_line("url=https://oidc.example/token"),
        "{}",
        ran.stdout
    );
    assert!(ran.has_line("token=***"), "{}", ran.stdout);
    Ok(())
}

#[test]
fn oidc_request_variables_are_absent_without_a_generate_id_token_url() -> Result<()> {
    let scratch = Scratch::new()?;
    let mut message = job(vec![run(
        "a",
        "echo \"url=${ACTIONS_ID_TOKEN_REQUEST_URL-unset}\"\necho \"token=${ACTIONS_ID_TOKEN_REQUEST_TOKEN-unset}\"",
    )]);
    message["Resources"] = json!({"Endpoints": [{
        "Name": "SystemVssConnection",
        "Url": "https://pipelines.example/",
        "Data": {},
        "Authorization": {"Scheme": "OAuth", "Parameters": {"AccessToken": "tok-oidc-9"}}
    }]});
    let ran = run_message(&scratch, &message)?;
    assert!(ran.has_line("url=unset"), "{}", ran.stdout);
    assert!(ran.has_line("token=unset"), "{}", ran.stdout);
    Ok(())
}

#[tokio::test]
async fn a_summary_that_reports_zero_length_is_skipped_without_an_annotation() -> Result<()> {
    let (run, _) = execute(
        &job(vec![run(
            "a",
            "for file in \"$RUNNER_TEMP\"/_runner_file_commands/summary_*; do rm -f \"$file\"; : > \"$file\"; done",
        )]),
        &Scratch::new()?,
        &AdapterRegistry::empty(),
        JobCancel::new(),
    )
    .await?;
    assert_eq!(run.result, JobResult::Succeeded);
    assert!(run.annotations.is_empty(), "{:?}", run.annotations);
    assert!(run.steps[0].summary_path.is_none());
    Ok(())
}

#[tokio::test]
async fn a_summary_over_the_limit_is_dropped_with_an_error_annotation() -> Result<()> {
    let (run, _) = execute(
        &job(vec![run(
            "a",
            "head -c 1100000 /dev/zero | tr '\\0' a > \"$GITHUB_STEP_SUMMARY\"",
        )]),
        &Scratch::new()?,
        &AdapterRegistry::empty(),
        JobCancel::new(),
    )
    .await?;
    let messages: Vec<&str> = run
        .annotations
        .iter()
        .map(|annotation| annotation.message.as_str())
        .collect();
    assert_eq!(
        messages,
        ["Step summary exceeds the 1048576 byte limit and was dropped."]
    );
    assert!(run.steps[0].summary_path.is_none());
    Ok(())
}

#[test]
fn step_files_and_temp_directories_belong_to_the_owner() -> Result<()> {
    let scratch = Scratch::new()?;
    let message = job(vec![run(
        "a",
        "ls -lL \"$0\" \"$GITHUB_OUTPUT\" \"$GITHUB_ENV\" \"$GITHUB_PATH\" \"$GITHUB_STEP_SUMMARY\" \"$RUNNER_TEMP/_github_workflow/event.json\" | cut -c1-10\nls -ld \"$RUNNER_TEMP\" \"$RUNNER_TEMP/_runner_file_commands\" \"$RUNNER_TEMP/_github_workflow\" | cut -c1-10\nls -ld \"$(dirname \"$RUNNER_TEMP\")\" | sed 's/^/root:/' | cut -c1-15",
    )]);
    let path = write_job(&scratch, &message)?;
    let inner = bounded(&scratch, &path);
    let mut wrapped = Command::new("sh");
    wrapped
        .arg("-c")
        .arg("umask 022; exec \"$0\" \"$@\"")
        .arg(inner.get_program())
        .args(inner.get_args());
    let ran = finished(wrapped)?;
    let files = ran
        .stdout
        .lines()
        .filter(|line| *line == "-rw-------" || *line == "-r--------")
        .count();
    let dirs = ran
        .stdout
        .lines()
        .filter(|line| *line == "drwx------")
        .count();
    assert_eq!((files, dirs), (6, 3), "{}", ran.stdout);

    let mut default_dirs = Command::new("sh");
    default_dirs
        .arg("-c")
        .arg("umask 022; exec \"$0\" \"$@\"")
        .arg(binary(&path).get_program())
        .args(binary(&path).get_args());
    let ran = finished(default_dirs)?;
    assert!(
        ran.stdout.lines().any(|line| line == "root:drwx------"),
        "{}",
        ran.stdout
    );
    Ok(())
}
