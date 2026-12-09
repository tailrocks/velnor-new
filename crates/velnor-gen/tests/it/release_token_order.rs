// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Value, json};

pub(crate) const CHECKOUT: &str = "actions/checkout";
const APP_TOKEN: &str = "actions/create-github-app-token";
const SETUP_HELPER: &str = "tailrocks/velnor-new/actions/setup-velnor";
const TOKEN_OUTPUT: &str = "steps.private-token.outputs.token";
const SECRET: &str = "${{ secrets.";

pub(crate) fn jobs(workflow: &Value) -> Result<&serde_json::Map<String, Value>, Box<dyn Error>> {
    Ok(workflow["jobs"].as_object().ok_or("no jobs")?)
}

pub(crate) fn steps(job: &Value) -> &[Value] {
    job["steps"].as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn uses(step: &Value, action: &str) -> bool {
    step["uses"]
        .as_str()
        .is_some_and(|used| used.starts_with(action))
}

pub(crate) fn holds_secret(step: &Value) -> bool {
    step.to_string().contains(SECRET)
}

fn run_starts_with(step: &Value, prefix: &str) -> bool {
    step["run"]
        .as_str()
        .is_some_and(|run| run.starts_with(prefix))
}

fn holds_token(step: &Value) -> bool {
    holds_secret(step) || step.to_string().contains(TOKEN_OUTPUT)
}

fn mints(step: &Value) -> bool {
    uses(step, APP_TOKEN) || run_starts_with(step, "velnor-ci app-token ")
}

fn fetches(step: &Value) -> bool {
    run_starts_with(step, "velnor-ci fetch ")
}

fn trusted(step: &Value) -> bool {
    uses(step, CHECKOUT)
        || uses(step, SETUP_HELPER)
        || mints(step)
        || fetches(step)
        || run_starts_with(step, "echo \"MBX_CACHE_DIR=")
        || run_starts_with(step, "test -n \"$VERIFIED\"")
        || run_starts_with(step, "test -n \"$COMMIT\"")
}

fn token_precedes_untrusted(steps: &[Value]) -> Result<(), String> {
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
        .position(|step| !trusted(step))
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

/// One `velnor-ci` command and nothing else: no second line, chaining, pipe or substitution.
fn helper_command(step: &Value, subcommand: &str) -> bool {
    let single = step["run"].as_str().is_some_and(|run| {
        !run.contains(['\n', ';', '&', '|', '`']) && !run.contains("$(")
    });
    single
        && (run_starts_with(step, &format!("velnor-ci {subcommand}"))
            || run_starts_with(step, &format!(". \"$VELNOR_EXEC\" {subcommand}")))
}

/// The handoff shape (helper 0.1.126 and later): the App key and the minted token live only in
/// the environment-gated `private-sources` job. Secrets are scoped to a step, so `actions/checkout`
/// and the cache restore may run before the first step that holds one; from the first secret to the
/// last token holder every step is a `velnor-ci` helper command, the first mints and the last
/// fetches. No `build-` job holds any secret or the token: it only receives the sealed sources.
pub(crate) fn handoff_holds_the_key_and_token_only_in_the_private_sources_job(
    workflow: &Value,
) -> Result<(), Box<dyn Error>> {
    let jobs = jobs(workflow)?;
    let producer = steps(jobs.get("private-sources").ok_or("no private-sources job")?);
    let checkout = producer
        .iter()
        .position(|step| uses(step, CHECKOUT))
        .ok_or("no checkout")?;
    let first = producer.iter().position(holds_secret).ok_or("no step holds a secret")?;
    let last = producer
        .iter()
        .rposition(|step| step.to_string().contains("steps.private-token"))
        .ok_or("no step holds the private token")?;
    if !(checkout < first
        && helper_command(&producer[first], "app-token ")
        && helper_command(&producer[last], "fetch ")
        && producer[first..=last].iter().all(|step| helper_command(step, "")))
    {
        return Err(format!("checkout {checkout}, first secret {first}, last token {last}").into());
    }
    for (id, job) in jobs {
        let text = job.to_string();
        if id.starts_with("build-") && (text.contains(SECRET) || text.contains("private-token")) {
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
            token_precedes_untrusted(steps(job)).map_err(|e| format!("{id}: {e}"))?;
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
        assert_eq!(token_precedes_untrusted(&steps).is_ok(), accepted, "{steps:?}");
    }
}
