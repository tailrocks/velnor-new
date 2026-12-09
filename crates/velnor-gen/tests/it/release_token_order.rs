// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Value, json};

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

fn strings<'a>(value: &'a Value, found: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => found.push(text),
        Value::Array(items) => items.iter().for_each(|item| strings(item, found)),
        Value::Object(map) => map.values().for_each(|item| strings(item, found)),
        _ => {}
    }
}

fn names_secrets(expression: &str) -> bool {
    let word = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.');
    expression.match_indices("secrets").any(|(at, name)| {
        let bytes = expression.as_bytes();
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let after = bytes.get(at + name.len()).copied();
        !before.is_some_and(word) && !after.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

pub(crate) fn references_secrets(value: &Value) -> bool {
    let mut found = Vec::new();
    strings(value, &mut found);
    found.into_iter().any(|text| {
        text.split("${{")
            .skip(1)
            .any(|rest| names_secrets(rest.split("}}").next().unwrap_or(rest)))
    })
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

fn overrides_command_resolution(step: &Value) -> bool {
    let env = &step["env"];
    ["VELNOR_EXEC", "BASH_ENV", "PATH"]
        .iter()
        .any(|key| env.get(key).is_some())
        || step.get("shell").is_some()
        || step["run"]
            .as_str()
            .is_some_and(|run| run.contains("<(") || run.contains(">("))
}

fn helper_command(step: &Value, subcommands: &[&str]) -> bool {
    let single = step["run"].as_str().is_some_and(plain_run);
    single
        && !overrides_command_resolution(step)
        && subcommands.iter().any(|subcommand| {
            run_starts_with(step, &format!("velnor-ci {subcommand}"))
                || run_starts_with(step, &format!(". \"$VELNOR_EXEC\" {subcommand}"))
        })
}

const HELPERS: &[&str] = &[""];
const FETCHES: &[&str] = &["fetch ", "fetch-assets "];

fn consumes(step: &Value, id: &str) -> bool {
    step.to_string().contains(&format!("steps.{id}."))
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
    let producer = steps(jobs.get("private-sources").ok_or("no private-sources job")?);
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
    for &mint in &mints {
        let last = token_window(producer, mint)?;
        if let Some(step) = producer[mint..=last].iter().find(|step| !helper_command(step, HELPERS)) {
            return Err(format!("checkout {checkout}, first secret {mint}, last token {last}: {}", step["name"]).into());
        }
    }
    for (at, step) in producer.iter().enumerate() {
        if holds_secret(step) && !helper_command(step, HELPERS) {
            return Err(format!("checkout {checkout}, secret step {at} is not a helper command").into());
        }
    }
    for (id, job) in jobs {
        if id.starts_with("build-") && (references_secrets(job) || job.to_string().contains("private-token")) {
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
