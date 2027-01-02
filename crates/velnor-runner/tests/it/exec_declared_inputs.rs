// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;
use futures_util::FutureExt;
use serde_json::{Value, json};
use velnor_runner::exec::{
    ActionId, AdapterRegistry, BuiltinAction, JobCancel, JobResult, StepContext, StepFuture,
    StepResult,
};

use crate::exec_builder::{execute, expression, job, literal, step, with};
use crate::exec_support::Scratch;

struct Probe;

impl BuiltinAction for Probe {
    fn id(&self) -> ActionId {
        ActionId::SetupVelnor
    }

    fn handles(&self, reference: &str) -> bool {
        reference == "actions/foo@v1"
    }

    fn run<'a>(&'a self, ctx: &'a mut StepContext<'_>) -> StepFuture<'a> {
        async move {
            let name = ctx.inputs.get("name").cloned().unwrap_or_default();
            ctx.log(&format!("probe-saw name={name}"));
            Ok((StepResult::Succeeded, None))
        }
        .boxed()
    }
}

fn probe_step(inputs: Value) -> Value {
    let step = with(
        step("probe", literal("unused")),
        "Reference",
        json!({"Type": "repository", "Name": "actions/foo", "Ref": "v1", "RepositoryType": "GitHub"}),
    );
    with(step, "Inputs", inputs)
}

async fn run_probe(inputs: Value) -> Result<(JobResult, Vec<String>)> {
    run_probe_step(probe_step(inputs)).await
}

async fn run_probe_step(step: Value) -> Result<(JobResult, Vec<String>)> {
    let mut adapters = AdapterRegistry::empty();
    adapters.register(Box::new(Probe));
    let (run, lines) = execute(
        &job(vec![step]),
        &Scratch::new()?,
        &adapters,
        JobCancel::new(),
    )
    .await?;
    Ok((run.result, lines))
}

fn saw_name(lines: &[String], name: &str) -> bool {
    lines
        .iter()
        .any(|line| line == &format!("probe-saw name={name}"))
}

fn malformed_values() -> [(Value, &'static str); 4] {
    [
        (json!({"type": 1, "seq": []}), "type 1"),
        (json!({"type": 2, "map": []}), "type 2"),
        (json!(["a"]), "array"),
        (json!({"type": 99}), "type 99"),
    ]
}

async fn assert_malformed_values_refused(condition: Option<&str>) -> Result<()> {
    for (value, what) in malformed_values() {
        let step =
            probe_step(json!({"type": 2, "map": [{"key": literal("name"), "value": value}]}));
        let step = if let Some(condition) = condition {
            with(step, "Condition", json!(condition))
        } else {
            step
        };
        let (result, lines) = run_probe_step(step).await?;
        assert_eq!(result, JobResult::Failed, "{lines:?}");
        assert!(
            lines.iter().any(|line| line
                == &format!("unsupported: actions/foo@v1 unsupported template token {what}")),
            "{lines:?}"
        );
        assert!(
            !lines.iter().any(|line| line.starts_with("probe-saw")),
            "{lines:?}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn an_expression_valued_with_runs_the_step_with_the_evaluated_inputs() -> Result<()> {
    let (result, lines) = run_probe(expression("fromJSON('{\"name\":\"b\"}')")).await?;
    assert_eq!(result, JobResult::Succeeded, "{lines:?}");
    assert!(saw_name(&lines, "b"), "{lines:?}");
    Ok(())
}

#[tokio::test]
async fn an_expression_input_name_runs_the_step_with_the_evaluated_name() -> Result<()> {
    let inputs = json!({"type": 2, "map": [{"key": expression("'name'"), "value": literal("b")}]});
    let (result, lines) = run_probe(inputs).await?;
    assert_eq!(result, JobResult::Succeeded, "{lines:?}");
    assert!(saw_name(&lines, "b"), "{lines:?}");
    Ok(())
}

#[tokio::test]
async fn a_template_string_input_name_runs_the_step_with_the_evaluated_name() -> Result<()> {
    let inputs = json!({"type": 2, "map": [{
        "key": literal("${{ 'na' }}me"),
        "value": literal("b")
    }]});
    let (result, lines) = run_probe(inputs).await?;
    assert_eq!(result, JobResult::Succeeded, "{lines:?}");
    assert!(saw_name(&lines, "b"), "{lines:?}");
    Ok(())
}

#[tokio::test]
async fn a_malformed_with_value_refuses_the_job_before_the_first_step() -> Result<()> {
    assert_malformed_values_refused(None).await
}

#[tokio::test]
async fn a_malformed_with_value_refuses_even_when_the_step_condition_is_false() -> Result<()> {
    assert_malformed_values_refused(Some("false")).await
}

#[tokio::test]
async fn a_malformed_inputs_token_refuses_the_job_with_its_own_error() -> Result<()> {
    let (result, lines) = run_probe(json!({"type": "x"})).await?;
    assert_eq!(result, JobResult::Failed, "{lines:?}");
    assert!(
        lines.iter().any(|line| line
            == "unsupported: actions/foo@v1 Unexpected template token: the token type must be an integer"),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.starts_with("probe-saw")),
        "{lines:?}"
    );
    Ok(())
}
