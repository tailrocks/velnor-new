// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value;
use velnor_render::rendered_pins;
use velnor_workflows::reads_secret_in_value;

pub(crate) use crate::release_token_pin::steps;
use crate::release_token_pin::{PRODUCER, Rendered, is_secret_job, secret_job_ids, token_jobs_are_pinned};
use crate::token_identity::mints_a_token;
use crate::token_shapes::Shapes;

pub(crate) const BUILD: &str = "build-app-linux-x64";
pub(crate) const CHECKOUT_LABEL: &str = "checkout";
pub(crate) const CHECKOUT: &str = "actions/checkout";
pub(crate) const MISE_ACTION: &str = "jdx/mise-action";

pub(crate) fn runs_action(step: &Value, action: &str) -> bool {
    rendered_pins()
        .iter()
        .any(|pin| pin.action == action && step["uses"] == format!("{}@{}", pin.action, pin.commit))
}

pub(crate) fn jobs(workflow: &Value) -> Result<&serde_json::Map<String, Value>, Box<dyn Error>> {
    Ok(workflow["jobs"].as_object().ok_or("no jobs")?)
}

pub(crate) fn holds_secret(step: &Value) -> bool {
    reads_secret_in_value(step)
}

pub(crate) fn consumes_the_producer(job: &Value) -> bool {
    match &job["needs"] {
        Value::String(need) => need == PRODUCER,
        Value::Array(needs) => needs.iter().any(|need| need == PRODUCER),
        _ => false,
    }
}

pub(crate) fn handoff_holds_the_key_and_token_only_in_the_private_sources_job(
    rendered: &Rendered,
) -> Result<(), Box<dyn Error>> {
    let shapes = Shapes::reviewed()?;
    let workflow = &rendered.workflow;
    let jobs = jobs(workflow)?;
    let producer = steps(jobs.get(PRODUCER).ok_or("no private-sources job")?);
    token_jobs_are_pinned(rendered)?;
    let checkout = producer
        .iter()
        .position(|step| shapes.labelled(step, CHECKOUT_LABEL))
        .ok_or("no checkout")?;
    let first = producer
        .iter()
        .position(mints_a_token)
        .ok_or("the producer mints no token")?;
    if checkout >= first {
        return Err(format!("checkout {checkout}, first mint {first}").into());
    }
    for (id, job) in jobs {
        if consumes_the_producer(job) && is_secret_job(workflow, job) {
            return Err(format!("{id} consumes the sources and holds a secret or the token").into());
        }
    }
    Ok(())
}

pub(crate) fn builds_take_the_token_before_untrusted_steps(
    rendered: &Rendered,
) -> Result<(), Box<dyn Error>> {
    token_jobs_are_pinned(rendered)?;
    let jobs = jobs(&rendered.workflow)?;
    if secret_job_ids(&rendered.workflow).iter().any(|id| id == BUILD) {
        return Ok(());
    }
    let producer = jobs.get(PRODUCER).ok_or("no private-sources job")?;
    if !is_secret_job(&rendered.workflow, producer) {
        return Err(format!("neither {BUILD} nor {PRODUCER} takes a token").into());
    }
    let producer_steps = steps(producer);
    let token = producer_steps
        .iter()
        .position(|step| step["id"].as_str().is_some_and(|id| id.starts_with("private-token-")))
        .ok_or("the private-sources job has no token step")?;
    let stage = producer_steps
        .iter()
        .position(|step| step["run"].as_str().is_some_and(|run| run.starts_with("velnor-ci sources stage --job-key ")))
        .ok_or("the private-sources job has no stage step")?;
    if token >= stage {
        return Err(format!("the private-sources token at {token} follows its stage at {stage}").into());
    }
    Ok(())
}
