// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Value, json};

pub(crate) const CHECKOUT: &str = "actions/checkout";
const APP_TOKEN: &str = "actions/create-github-app-token";
const SETUP_HELPER: &str = "tailrocks/velnor-new/actions/setup-velnor";
const SECRET: &str = "${{ secrets.";
/// The App private key that mints the private token. The hand-off signing key is a different
/// secret and never reaches the token, so a step that holds only that key is not a token holder.
const APP_KEY: &str = "secrets.DEPS_APP_PRIVATE_KEY";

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

fn holds_token(step: &Value, token: &str) -> bool {
    let text = step.to_string();
    text.contains(APP_KEY) || text.contains(&format!("steps.{token}.outputs.token"))
}

pub(crate) fn mints(step: &Value) -> bool {
    uses(step, APP_TOKEN) || private_mint(step)
}

/// The hand-off producer mints the private-sources token with the pinned helper. The release App
/// mint also runs `velnor-ci app-token`, with its own key, so the key tells them apart.
pub(crate) fn private_mint(step: &Value) -> bool {
    run_starts_with(step, "velnor-ci app-token ") && step.to_string().contains(APP_KEY)
}

fn fetches(step: &Value) -> bool {
    run_starts_with(step, "velnor-ci fetch ")
}

fn trusted(step: &Value) -> bool {
    uses(step, CHECKOUT)
        || uses(step, SETUP_HELPER)
        || mints(step)
        || fetches(step)
        || run_starts_with(step, "velnor-ci sources budget ")
        || run_starts_with(step, "velnor-ci sources stage ")
        || run_starts_with(step, "echo \"MBX_CACHE_DIR=")
        || run_starts_with(step, "test -n \"$VERIFIED\"")
        || run_starts_with(step, "test -n \"$COMMIT\"")
}

fn token_precedes_untrusted(steps: &[Value]) -> Result<(), String> {
    let minted = steps
        .iter()
        .position(mints)
        .ok_or("no step mints the private token")?;
    let token = steps[minted]["id"]
        .as_str()
        .ok_or("the minting step has no id")?;
    let checkout = steps
        .iter()
        .position(|step| uses(step, CHECKOUT))
        .ok_or("no checkout")?;
    let first = steps
        .iter()
        .position(|step| holds_token(step, token))
        .ok_or("no step holds the private token")?;
    let last = steps
        .iter()
        .rposition(|step| holds_token(step, token))
        .ok_or("no step holds the private token")?;
    let untrusted = steps
        .iter()
        .position(|step| !trusted(step))
        .ok_or("every step is trusted")?;
    if first != minted || !fetches(&steps[last]) {
        return Err(format!(
            "the token is not minted first and revoked by the fetch last: minted at {minted}, first holder {first}, last holder {last}"
        ));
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

/// Every job that mints the private-sources token takes it before any untrusted step. From the
/// hand-off helper on, that job is the hand-off producer; below it, the build jobs hold the token.
pub(crate) fn minters_take_the_token_before_untrusted_steps(
    workflow: &Value,
) -> Result<(), Box<dyn Error>> {
    let mut minters = 0;
    for (id, job) in jobs(workflow)? {
        if steps(job).iter().any(private_mint) {
            minters += 1;
            token_precedes_untrusted(steps(job)).map_err(|e| format!("{id}: {e}"))?;
        }
    }
    assert!(minters > 0);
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
