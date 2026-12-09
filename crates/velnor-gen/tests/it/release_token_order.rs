// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Value, json};

use crate::release_expression::{expressions, names_secrets, names_step};

pub(crate) const CHECKOUT: &str = "actions/checkout";
const APP_TOKEN: &str = "actions/create-github-app-token";
const SETUP_HELPER: &str = "tailrocks/velnor-new/actions/setup-velnor";
const TOKEN_OUTPUT: &str = "steps.private-token.outputs.token";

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

pub(crate) fn references_secrets(value: &Value) -> bool {
    expressions(value).iter().any(|tokens| names_secrets(tokens))
}

pub(crate) fn holds_secret(step: &Value) -> bool {
    references_secrets(step)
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

fn plain_run(run: &str) -> bool {
    !run.contains(['\n', ';', '&', '|', '`']) && !run.contains("$(")
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    workflow: &'a Value,
    job: &'a Value,
}

fn env_overrides(scope: &Value) -> bool {
    match scope.get("env") {
        None => false,
        Some(Value::Object(env)) => env.keys().any(|key| {
            ["VELNOR_EXEC", "BASH_ENV", "PATH"]
                .iter()
                .any(|name| key.eq_ignore_ascii_case(name))
        }),
        Some(_) => true,
    }
}

fn overrides_command_resolution(scope: Scope<'_>, step: &Value) -> bool {
    [scope.workflow, scope.job, step].into_iter().any(env_overrides)
        || step["run"]
            .as_str()
            .is_some_and(|run| run.contains("<(") || run.contains(">("))
}

fn helper_command(scope: Scope<'_>, step: &Value, subcommands: &[&str]) -> bool {
    let single = step["run"].as_str().is_some_and(plain_run);
    single
        && !overrides_command_resolution(scope, step)
        && subcommands.iter().any(|subcommand| {
            run_starts_with(step, &format!("velnor-ci {subcommand}"))
                || run_starts_with(step, &format!(". \"$VELNOR_EXEC\" {subcommand}"))
        })
}

const DEFAULT_SHELL: &str = "bash -p {0}";

fn effective_shell<'a>(scope: Scope<'a>, step: &'a Value) -> Option<&'a str> {
    [step, &scope.job["defaults"]["run"], &scope.workflow["defaults"]["run"]]
        .into_iter()
        .find_map(|level| level["shell"].as_str())
}

fn bash_func_env(level: &Value) -> bool {
    match level.get("env") {
        None => false,
        Some(Value::Object(env)) => env.keys().any(|key| key.to_ascii_lowercase().starts_with("bash_func_")),
        Some(_) => true,
    }
}

fn producer_is_pinned(scope: Scope<'_>, producer: &[Value]) -> Result<(), String> {
    if scope.job.get("container").is_some() || scope.job.get("services").is_some() {
        return Err("the producer job has a container or services".to_owned());
    }
    if [scope.workflow, scope.job].into_iter().chain(producer).any(bash_func_env) {
        return Err("a BASH_FUNC_ env key reaches the producer job".to_owned());
    }
    match producer.iter().find(|step| step.get("run").is_some() && effective_shell(scope, step) != Some(DEFAULT_SHELL)) {
        Some(step) => Err(format!("the shell of {} is not {DEFAULT_SHELL}", step["name"])),
        None => Ok(()),
    }
}
const HELPERS: &[&str] = &[""];
const FETCHES: &[&str] = &["fetch ", "fetch-assets "];

fn consumes(step: &Value, id: &str) -> bool {
    expressions(step).iter().any(|tokens| names_step(tokens, id))
}

fn cache_helper(step: &Value) -> bool {
    uses(step, "actions/cache/")
}

fn token_window(scope: Scope<'_>, steps: &[Value], mint: usize) -> Result<usize, String> {
    let id = steps[mint]["id"].as_str().ok_or("a mint step has no id")?;
    let last = steps
        .iter()
        .rposition(|step| consumes(step, id))
        .ok_or_else(|| format!("no step consumes the token of {id}"))?;
    if last > mint && helper_command(scope, &steps[last], FETCHES) {
        Ok(last)
    } else {
        Err(format!("the token of {id} is not consumed by a fetch last"))
    }
}

pub(crate) fn handoff_holds_the_key_and_token_only_in_the_private_sources_job(
    workflow: &Value,
) -> Result<(), Box<dyn Error>> {
    let jobs = jobs(workflow)?;
    let job = jobs.get("private-sources").ok_or("no private-sources job")?;
    let scope = Scope { workflow, job };
    let producer = steps(job);
    producer_is_pinned(scope, producer)?;
    let checkout = producer
        .iter()
        .position(|step| uses(step, CHECKOUT))
        .ok_or("no checkout")?;
    let mints: Vec<usize> = (0..producer.len())
        .filter(|&at| helper_command(scope, &producer[at], &["app-token "]) && holds_secret(&producer[at]))
        .collect();
    let first = *mints.first().ok_or("no step holds a secret")?;
    if checkout >= first {
        return Err(format!("checkout {checkout}, first secret {first}").into());
    }
    let mut previous_last: Option<usize> = None;
    for &mint in &mints {
        let last = token_window(scope, producer, mint)?;
        if let Some(step) = producer[mint..=last].iter().find(|step| !helper_command(scope, step, HELPERS)) {
            return Err(format!("checkout {checkout}, first secret {mint}, last token {last}: {}", step["name"]).into());
        }
        let gap = previous_last.map_or(&[][..], |end| producer.get(end + 1..mint).unwrap_or_default());
        if let Some(step) = gap.iter().find(|step| !cache_helper(step)) {
            return Err(format!("between token windows: {}", step["name"]).into());
        }
        previous_last = Some(previous_last.map_or(last, |end| end.max(last)));
    }
    for (at, step) in producer.iter().enumerate() {
        if holds_secret(step) && !helper_command(scope, step, HELPERS) {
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
