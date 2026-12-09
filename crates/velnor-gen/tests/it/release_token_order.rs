// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Value, json};

use crate::release_expression::{expressions, names_secrets, names_step};
pub(crate) use crate::release_token_pin::{CHECKOUT, steps, uses};
use crate::release_token_pin::{
    PRODUCER, cache_helper, fetches, helper_command, mints, pinned_token_jobs, token_job_is_pinned,
    trusted,
};

const TOKEN_OUTPUT: &str = "steps.private-token.outputs.token";

pub(crate) fn jobs(workflow: &Value) -> Result<&serde_json::Map<String, Value>, Box<dyn Error>> {
    Ok(workflow["jobs"].as_object().ok_or("no jobs")?)
}

pub(crate) fn references_secrets(value: &Value) -> bool {
    expressions(value).iter().any(|tokens| names_secrets(tokens))
}

pub(crate) fn holds_secret(step: &Value) -> bool {
    references_secrets(step)
}

fn holds_token(step: &Value) -> bool {
    holds_secret(step) || step.to_string().contains(TOKEN_OUTPUT)
}

fn token_precedes_untrusted(id: &str, steps: &[Value]) -> Result<(), String> {
    let checkout = steps
        .iter()
        .position(|step| uses(step, CHECKOUT))
        .ok_or("no checkout")?;
    let first = steps
        .iter()
        .position(holds_token)
        .ok_or("no step holds the private token")?;
    let last = steps
        .iter()
        .rposition(holds_token)
        .ok_or("no step holds the private token")?;
    let untrusted = steps
        .iter()
        .position(|step| !trusted(id, step))
        .ok_or("every step is trusted")?;
    if !mints(&steps[first]) || !fetches(&steps[last]) {
        return Err("the token is not minted first and revoked by the fetch last".to_owned());
    }
    if checkout < first && last < untrusted {
        Ok(())
    } else {
        Err(format!(
            "checkout {checkout}, first token {first}, last token {last}, first untrusted {untrusted}: {}",
            steps[untrusted]["name"]
        ))
    }
}

const HELPERS: &[&str] = &[""];
const FETCHES: &[&str] = &["fetch ", "fetch-assets "];

fn consumes(step: &Value, id: &str) -> bool {
    expressions(step).iter().any(|tokens| names_step(tokens, id))
}

fn token_window(steps: &[Value], mint: usize) -> Result<usize, String> {
    let id = steps[mint]["id"].as_str().ok_or("a mint step has no id")?;
    let last = steps
        .iter()
        .rposition(|step| consumes(step, id))
        .ok_or_else(|| format!("no step consumes the token of {id}"))?;
    if last > mint && helper_command(&steps[last], FETCHES) {
        Ok(last)
    } else {
        Err(format!("the token of {id} is not consumed by a fetch last"))
    }
}

pub(crate) fn handoff_holds_the_key_and_token_only_in_the_private_sources_job(
    workflow: &Value,
) -> Result<(), Box<dyn Error>> {
    let jobs = jobs(workflow)?;
    let job = jobs.get(PRODUCER).ok_or("no private-sources job")?;
    pinned_token_jobs(workflow)?;
    let producer = steps(job);
    let checkout = producer
        .iter()
        .position(|step| uses(step, CHECKOUT))
        .ok_or("no checkout")?;
    let mints: Vec<usize> = (0..producer.len())
        .filter(|&at| helper_command(&producer[at], &["app-token "]) && holds_secret(&producer[at]))
        .collect();
    let first = *mints.first().ok_or("no step holds a secret")?;
    if checkout >= first {
        return Err(format!("checkout {checkout}, first secret {first}").into());
    }
    let mut previous_last: Option<usize> = None;
    for &mint in &mints {
        let last = token_window(producer, mint)?;
        if let Some(step) = producer[mint..=last].iter().find(|step| !helper_command(step, HELPERS)) {
            return Err(format!("checkout {checkout}, first secret {mint}, last token {last}: {}", step["name"]).into());
        }
        let gap = previous_last.map_or(&[][..], |end| producer.get(end + 1..mint).unwrap_or_default());
        if let Some(step) = gap.iter().find(|step| !cache_helper(step)) {
            return Err(format!("between token windows: {}", step["name"]).into());
        }
        previous_last = Some(previous_last.map_or(last, |end| end.max(last)));
    }
    for (at, step) in producer.iter().enumerate() {
        if holds_secret(step) && !helper_command(step, HELPERS) {
            return Err(format!("checkout {checkout}, secret step {at} is not a helper command").into());
        }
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
    workflow: &Value,
) -> Result<(), Box<dyn Error>> {
    let mut builds = 0;
    for (id, job) in jobs(workflow)? {
        if id.starts_with("build-") {
            builds += 1;
            token_job_is_pinned(workflow, id, job)?;
            token_precedes_untrusted(id, steps(job)).map_err(|e| format!("{id}: {e}"))?;
        }
    }
    assert!(builds > 0);
    Ok(())
}

#[test]
fn the_ordering_check_refuses_every_order_that_runs_untrusted_code_while_a_token_is_alive() {
    let checkout = json!({"uses": "actions/checkout@v6"});
    let setup = json!({"uses": "tailrocks/velnor-new/actions/setup-velnor@v1"});
    let mint = json!({"id": "private-token", "run": "velnor-ci app-token --owner=acme", "env": {"KEY": "${{ secrets.DEPS_APP_PRIVATE_KEY }}"}});
    let fetch = json!({"run": "velnor-ci fetch --manifest-path Cargo.toml", "env": {"VELNOR_PRIVATE_TOKEN": "${{ steps.private-token.outputs.token }}"}});
    let tools = json!({"name": "Install tools", "uses": "jdx/mise-action@v3"});
    let leak = json!({"name": "Leak", "run": "echo ${{ secrets.DEPS_APP_PRIVATE_KEY }}"});
    let cases = [
        (vec![&checkout, &setup, &mint, &fetch, &tools], true),
        (vec![&checkout, &setup, &mint, &tools, &fetch], false),
        (vec![&checkout, &tools, &mint, &fetch], false),
        (vec![&checkout, &mint, &leak, &fetch, &tools], false),
        (vec![&checkout, &leak, &mint, &fetch, &tools], false),
        (vec![&checkout, &mint, &tools], false),
        (vec![&mint, &fetch, &checkout, &tools], false),
    ];
    for (steps, accepted) in cases {
        let steps: Vec<Value> = steps.into_iter().cloned().collect();
        assert_eq!(token_precedes_untrusted("build-app", &steps).is_ok(), accepted, "{steps:?}");
    }
}
