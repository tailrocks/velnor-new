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

fn run_is(step: &Value, exact: &str) -> bool {
    step["run"].as_str() == Some(exact)
}

/// Two spellings of the pinned helper: the release workflows call `velnor-ci`, the generated CI
/// workflow sources the launcher.
const HELPER_PREFIXES: [&str; 2] = ["velnor-ci ", ". \"$VELNOR_EXEC\" "];
/// Helper subcommands that run no checkout code. The list is closed: anything else is untrusted.
const HELPER_ALLOWED: [&str; 7] = [
    "app-token",
    "fetch",
    "private-token-allowed",
    "sources budget",
    "sources stage",
    "sources seal",
    "cache private-repo",
];
/// Shell syntax that chains a second command after an allowed one.
const CHAINING: [&str; 7] = [";", "&", "|", "$(", "`", "\n", ">"];
const CACHE_RESTORE: &str = "actions/cache/restore@55cc8345863c7cc4c66a329aec7e433d2d1c52a9";

/// The helper subcommand a step runs, with its arguments, when the run is one plain helper call.
fn helper_call(step: &Value) -> Option<&str> {
    let run = step["run"].as_str()?;
    let rest = HELPER_PREFIXES
        .iter()
        .find_map(|prefix| run.strip_prefix(prefix))?;
    (!CHAINING.iter().any(|chain| rest.contains(chain))).then_some(rest)
}

/// The helper subcommand name: the first word, or the first two for `sources` and `cache`.
fn helper_command(step: &Value) -> Option<String> {
    let mut words = helper_call(step)?.split(' ');
    let first = words.next()?;
    Some(match first {
        "sources" | "cache" => format!("{first} {}", words.next()?),
        _ => first.to_owned(),
    })
}

fn runs_helper(step: &Value, command: &str) -> bool {
    helper_command(step).is_some_and(|found| found == command)
}

/// A step holds the token `token` when it reads it, or when it holds the App key without being a
/// mint. A mint holds only the token it creates: another mint's key use is not a use of this token.
fn holds_token(step: &Value, token: &str) -> bool {
    let text = step.to_string();
    text.contains(&format!("steps.{token}.outputs.token"))
        || (text.contains(APP_KEY) && (!mints(step) || step["id"] == token))
}

pub(crate) fn mints(step: &Value) -> bool {
    uses(step, APP_TOKEN) || private_mint(step)
}

/// The hand-off producer mints the private-sources token with the pinned helper. The release App
/// mint also runs `app-token`, with its own key, so the key tells them apart.
pub(crate) fn private_mint(step: &Value) -> bool {
    runs_helper(step, "app-token") && step.to_string().contains(APP_KEY)
}

fn fetches(step: &Value) -> bool {
    runs_helper(step, "fetch")
}

fn trusted(step: &Value) -> bool {
    uses(step, CHECKOUT)
        || uses(step, SETUP_HELPER)
        || uses(step, CACHE_RESTORE)
        || mints(step)
        || fetches(step)
        || HELPER_ALLOWED.iter().any(|command| runs_helper(step, command))
        || run_starts_with(step, "echo \"MBX_CACHE_DIR=")
        || run_starts_with(step, "test -n \"$VERIFIED\"")
        || run_starts_with(step, "test -n \"$COMMIT\"")
        || run_is(step, "eval \"$VELNOR_HELPER_INSTALL_TOOLS\"")
        || run_is(step, "eval \"$VELNOR_HELPER_INSTALL_LAUNCHER\"")
        || run_is(step, "echo \"hash=$SOURCES_LOCKS\" >> \"$GITHUB_OUTPUT\"")
}

/// Every mint in the job takes its token after the checkout, holds it only through its own fetch,
/// and finishes before the first untrusted step.
pub(crate) fn token_precedes_untrusted(steps: &[Value]) -> Result<(), String> {
    let checkout = steps
        .iter()
        .position(|step| uses(step, CHECKOUT))
        .ok_or("no checkout")?;
    let untrusted = steps
        .iter()
        .position(|step| !trusted(step))
        .unwrap_or(steps.len());
    let mut minted_any = false;
    for (minted, mint) in steps.iter().enumerate().filter(|(_, step)| mints(step)) {
        minted_any = true;
        let token = mint["id"].as_str().ok_or("the minting step has no id")?;
        let holders = || steps.iter().enumerate().filter(|(_, step)| holds_token(step, token));
        let first = holders().next().map(|(index, _)| index).ok_or("no step holds the private token")?;
        let last = holders().next_back().map(|(index, _)| index).ok_or("no step holds the private token")?;
        if first != minted || !fetches(&steps[last]) {
            return Err(format!(
                "the token is not minted first and revoked by the fetch last: minted at {minted}, first holder {first}, last holder {last}"
            ));
        }
        if !(checkout < first && last < untrusted) {
            return Err(format!(
                "checkout {checkout}, first token {first}, last token {last}, first untrusted {untrusted}: {}",
                steps.get(untrusted).map_or(&Value::Null, |step| &step["name"])
            ));
        }
    }
    if minted_any { Ok(()) } else { Err("no step mints the private token".into()) }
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
