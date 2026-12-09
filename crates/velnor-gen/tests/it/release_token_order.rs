// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value;

use crate::release_expression::{expressions, names_secrets};
pub(crate) use crate::release_token_pin::{CHECKOUT, steps, uses};
use crate::release_token_pin::{
    PRODUCER, Rendered, is_token_job_of, mints, token_job_is_pinned, token_jobs_are_pinned,
};

pub(crate) fn jobs(workflow: &Value) -> Result<&serde_json::Map<String, Value>, Box<dyn Error>> {
    Ok(workflow["jobs"].as_object().ok_or("no jobs")?)
}

pub(crate) fn references_secrets(value: &Value) -> bool {
    expressions(value).iter().any(|tokens| names_secrets(tokens))
}

pub(crate) fn holds_secret(step: &Value) -> bool {
    references_secrets(step)
}

pub(crate) fn handoff_holds_the_key_and_token_only_in_the_private_sources_job(
    rendered: &Rendered,
) -> Result<(), Box<dyn Error>> {
    let workflow = &rendered.workflow;
    let jobs = jobs(workflow)?;
    let producer = steps(jobs.get(PRODUCER).ok_or("no private-sources job")?);
    token_jobs_are_pinned(rendered)?;
    let checkout = producer
        .iter()
        .position(|step| uses(step, CHECKOUT))
        .ok_or("no checkout")?;
    let first = producer
        .iter()
        .position(mints)
        .ok_or("the producer mints no token")?;
    if checkout >= first {
        return Err(format!("checkout {checkout}, first mint {first}").into());
    }
    for (id, job) in jobs {
        if id.starts_with("build-")
            && [job, &workflow["env"]]
                .into_iter()
                .any(|part| references_secrets(part) || part.to_string().contains("private-token"))
        {
            return Err(format!("{id} holds a secret or the token").into());
        }
    }
    Ok(())
}

pub(crate) fn builds_take_the_token_before_untrusted_steps(
    rendered: &Rendered,
) -> Result<(), Box<dyn Error>> {
    let mut builds = 0;
    for (id, job) in jobs(&rendered.workflow)? {
        if id.starts_with("build-") {
            builds += 1;
            if !is_token_job_of(&rendered.workflow, id) {
                return Err(format!("{id} does not take a token").into());
            }
            token_job_is_pinned(&rendered.workflow, &rendered.trusted, id, job)?;
        }
    }
    assert!(builds > 0);
    Ok(())
}
