// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::io::Write as _;

use anyhow::Result;
use futures_util::FutureExt;
use serde_json::{Value, json};
use velnor_runner::exec::{
    ActionId, ActionState, AdapterRegistry, BuiltinAction, ExecError, JobCancel, JobResult,
    PostFuture, StepContext, StepFuture, StepResult,
};

use crate::exec_builder::{execute, job, literal, step, with};
use crate::exec_support::Scratch;

const PREFIX: &str = "actions/ordered/";

struct Ordered;

fn name_of(reference: &str) -> &str {
    reference
        .strip_prefix(PREFIX)
        .and_then(|rest| rest.split_once('@'))
        .map_or("", |(name, _)| name)
}

fn record(ctx: &StepContext<'_>, line: &str) -> Result<(), ExecError> {
    let path = ctx.temp.join("order.log");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|source| ExecError::Invalid(format!("open {}: {source}", path.display())))?;
    writeln!(file, "{line}")
        .map_err(|source| ExecError::Invalid(format!("write {}: {source}", path.display())))
}

impl BuiltinAction for Ordered {
    fn id(&self) -> ActionId {
        ActionId::SetupVelnor
    }

    fn handles(&self, reference: &str) -> bool {
        !name_of(reference).is_empty()
    }

    fn run<'a>(&'a self, ctx: &'a mut StepContext<'_>) -> StepFuture<'a> {
        async move {
            let name = name_of(&ctx.reference).to_owned();
            record(ctx, &format!("run:{name}"))?;
            let mut state = BTreeMap::new();
            state.insert("name".to_owned(), name.clone());
            if ctx.inputs.get("fail").map(String::as_str) == Some("true") {
                return Ok((StepResult::Failed, Some(ActionState(state))));
            }
            if ctx.inputs.get("wait").map(String::as_str) == Some("true") {
                if let Some(cancel) = &ctx.cancel {
                    cancel.cancelled().await;
                }
                return Ok((StepResult::Cancelled, Some(ActionState(state))));
            }
            Ok((StepResult::Succeeded, Some(ActionState(state))))
        }
        .boxed()
    }

    fn post_run<'a>(&'a self, ctx: &'a mut StepContext<'_>, state: ActionState) -> PostFuture<'a> {
        async move {
            let name = state.0.get("name").cloned().unwrap_or_default();
            record(ctx, &format!("post:{name}"))?;
            ctx.set_output("post-ran", name.clone());
            if ctx.inputs.get("slow-post").map(String::as_str) == Some("true") {
                if let Some(cancel) = &ctx.cancel {
                    cancel.cancelled().await;
                }
                return Ok(StepResult::Cancelled);
            }
            if ctx.inputs.get("delay-post").map(String::as_str) == Some("true") {
                let marker = ctx.temp.join("post-started");
                std::fs::write(&marker, b"").map_err(|source| {
                    ExecError::Invalid(format!("write {}: {source}", marker.display()))
                })?;
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            }
            if ctx.inputs.get("cleanup").map(String::as_str) == Some("true") {
                let path = ctx.temp.join("cleanup.log");
                let script = format!("printf done > '{}'", path.display());
                let result = ctx
                    .run_process("sh", &["-c".to_owned(), script], &[])
                    .await?;
                return Ok(result);
            }
            if name == "guard-fail" {
                return Ok(StepResult::Failed);
            }
            Ok(StepResult::Succeeded)
        }
        .boxed()
    }
}

fn ordered(name: &str, inputs: &[(&str, Value)]) -> Value {
    let step = step(name, literal("unused"));
    let step = with(
        step,
        "Reference",
        json!({"Type": "repository", "Name": "actions/ordered", "Path": name, "Ref": "v1", "RepositoryType": "GitHub"}),
    );
    if inputs.is_empty() {
        return step;
    }
    let map: Vec<Value> = inputs
        .iter()
        .map(|(key, value)| json!({"key": literal(key), "value": value.clone()}))
        .collect();
    with(step, "Inputs", json!({"type": 2, "map": map}))
}

fn log(scratch: &Scratch) -> Vec<String> {
    std::fs::read_to_string(scratch.temp().join("order.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn registry() -> AdapterRegistry {
    let mut adapters = AdapterRegistry::empty();
    adapters.register(Box::new(Ordered));
    adapters
}

#[tokio::test]
async fn post_run_hooks_run_in_lifo_order_after_success() -> Result<()> {
    let scratch = Scratch::new()?;
    let message = job(vec![
        ordered("step-a", &[]),
        ordered("step-b", &[]),
        ordered("step-c", &[]),
    ]);
    let (run, _) = execute(&message, &scratch, &registry(), JobCancel::new()).await?;
    assert_eq!(run.result, JobResult::Succeeded);
    assert_eq!(
        log(&scratch),
        [
            "run:step-a",
            "run:step-b",
            "run:step-c",
            "post:step-c",
            "post:step-b",
            "post:step-a"
        ]
    );
    Ok(())
}

#[tokio::test]
async fn post_run_hooks_run_in_lifo_order_after_failure() -> Result<()> {
    let scratch = Scratch::new()?;
    let message = job(vec![
        ordered("step-a", &[]),
        ordered("step-b", &[("fail", literal("true"))]),
        ordered("step-c", &[]),
    ]);
    let (run, _) = execute(&message, &scratch, &registry(), JobCancel::new()).await?;
    assert_eq!(run.result, JobResult::Failed);
    assert_eq!(
        log(&scratch),
        ["run:step-a", "run:step-b", "post:step-b", "post:step-a"]
    );
    Ok(())
}

#[tokio::test]
async fn post_run_hooks_run_in_lifo_order_after_cancellation() -> Result<()> {
    let scratch = Scratch::new()?;
    let cancel = JobCancel::new();
    let triggered = cancel.clone();
    let trigger = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        triggered.cancel();
    });
    let message = job(vec![
        ordered("step-a", &[]),
        ordered("step-b", &[("wait", literal("true"))]),
    ]);
    let (run, _) = execute(&message, &scratch, &registry(), cancel).await?;
    trigger.await?;
    assert_eq!(run.result, JobResult::Cancelled);
    assert_eq!(
        log(&scratch),
        ["run:step-a", "run:step-b", "post:step-b", "post:step-a"]
    );
    Ok(())
}

#[tokio::test]
async fn a_failing_post_run_hook_fails_the_job_and_keeps_its_outputs() -> Result<()> {
    let scratch = Scratch::new()?;
    let mut message = job(vec![ordered("step-a", &[]), ordered("guard-fail", &[])]);
    message["JobOutputs"] = json!({
        "type": 2,
        "map": [{
            "key": literal("from-post"),
            "value": {"type": 3, "expr": "steps['guard-fail'].outputs['post-ran']"}
        }]
    });
    let (run, _) = execute(&message, &scratch, &registry(), JobCancel::new()).await?;
    assert_eq!(run.result, JobResult::Failed);
    assert_eq!(
        log(&scratch),
        [
            "run:step-a",
            "run:guard-fail",
            "post:guard-fail",
            "post:step-a"
        ]
    );
    assert_eq!(
        run.outputs.get("from-post").map(String::as_str),
        Some("guard-fail")
    );
    Ok(())
}

#[tokio::test]
async fn post_run_hooks_run_in_lifo_order_after_a_step_timeout() -> Result<()> {
    let scratch = Scratch::new()?;
    let slow = with(
        ordered("step-b", &[("wait", literal("true"))]),
        "TimeoutInMinutes",
        json!(0.005),
    );
    let message = job(vec![ordered("step-a", &[]), slow]);
    let (run, lines) = execute(&message, &scratch, &registry(), JobCancel::new()).await?;
    assert_eq!(run.result, JobResult::Failed);
    assert_eq!(
        log(&scratch),
        ["run:step-a", "run:step-b", "post:step-b", "post:step-a"]
    );
    assert!(
        lines
            .iter()
            .any(|line| line == "step 2 timed out after 0.005 minutes"),
        "{lines:?}"
    );
    Ok(())
}

async fn slow_post_scratch() -> Result<Scratch> {
    let scratch = Scratch::new()?;
    let message = job(vec![
        ordered("step-a", &[]),
        ordered("slow-post", &[("slow-post", literal("true"))]),
    ]);
    let (run, _) = execute(&message, &scratch, &registry(), JobCancel::new()).await?;
    assert_eq!(run.result, JobResult::Failed);
    assert_eq!(
        log(&scratch),
        ["run:step-a", "run:slow-post", "post:slow-post"]
    );
    Ok(scratch)
}

#[tokio::test]
async fn post_run_cleanup_runs_a_child_process_after_cancellation() -> Result<()> {
    let scratch = Scratch::new()?;
    let cancel = JobCancel::new();
    let triggered = cancel.clone();
    let trigger = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        triggered.cancel();
    });
    let message = job(vec![
        ordered("cleanup", &[("cleanup", literal("true"))]),
        ordered("wait", &[("wait", literal("true"))]),
    ]);
    let (run, _) = execute(&message, &scratch, &registry(), cancel).await?;
    trigger.await?;
    assert_eq!(run.result, JobResult::Cancelled);
    assert_eq!(
        log(&scratch),
        ["run:cleanup", "run:wait", "post:wait", "post:cleanup"]
    );
    assert_eq!(
        std::fs::read_to_string(scratch.temp().join("cleanup.log"))?,
        "done"
    );
    Ok(())
}

#[tokio::test]
async fn post_run_hooks_keep_running_when_cancellation_arrives_during_a_post() -> Result<()> {
    let scratch = Scratch::new()?;
    let cancel = JobCancel::new();
    let triggered = cancel.clone();
    let temp = scratch.temp().clone();
    let trigger = tokio::spawn(async move {
        for _ in 0..100 {
            if temp.join("post-started").exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        triggered.cancel();
    });
    let message = job(vec![ordered("delay", &[("delay-post", literal("true"))])]);
    let (run, _) = execute(&message, &scratch, &registry(), cancel).await?;
    trigger.await?;
    assert_eq!(run.result, JobResult::Cancelled);
    assert_eq!(log(&scratch), ["run:delay", "post:delay"]);
    Ok(())
}

#[tokio::test]
async fn a_post_run_hook_that_exceeds_its_timeout_stops_the_remaining_hooks() -> Result<()> {
    if !cfg!(feature = "test-support") {
        return Ok(());
    }
    if std::env::var("VELNOR_POST_TIMEOUT_CHILD").is_ok() {
        slow_post_scratch().await?;
        return Ok(());
    }
    let output = std::process::Command::new(std::env::current_exe()?)
        .arg("a_post_run_hook_that_exceeds_its_timeout_stops_the_remaining_hooks")
        .arg("--nocapture")
        .env("VELNOR_POST_TIMEOUT_CHILD", "1")
        .env("VELNOR_POST_TIMEOUT_MS", "50")
        .output()?;
    assert!(
        output.status.success(),
        "child: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}
