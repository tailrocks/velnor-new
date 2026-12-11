// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_render::APP_TOKEN_ACTION;
use velnor_workflows::{Invoked, invoked};

const RUNTIME_TOKEN: &str = "ACTIONS_RUNTIME_TOKEN";
const APP_TOKEN: &str = "app-token";
const PRINTERS: [&str; 2] = ["echo", "printf"];
const REVOKE_RUNS: [&str; 2] = ["velnor-ci revoke-token", ". \"$VELNOR_EXEC\" revoke-token"];
const REVOKE_KEYS: [&str; 5] = ["name", "if", "run", "env", "continue-on-error"];
const NON_WRITING: [&[&str]; 2] = [&["app-token"], &["release", "preflight"]];
pub(crate) const NON_MINTING_USES: [&str; 17] = [
    "./qualification/actions/composite",
    "./qualification/actions/docker",
    "./qualification/actions/post-fail",
    "actions/attest-build-provenance",
    "actions/cache",
    "actions/cache/restore",
    "actions/cache/save",
    "actions/checkout",
    "actions/download-artifact",
    "actions/github-script",
    "actions/upload-artifact",
    "docker/build-push-action",
    "docker/login-action",
    "docker/setup-buildx-action",
    "jdx/mise-action",
    "jdx/mr-boxington-action",
    "tailrocks/velnor-new/actions/setup-velnor",
];

fn names_helper(word: &str) -> bool {
    word.rsplit('/').next() == Some("velnor-ci") || word.contains("VELNOR_EXEC")
}

fn action_name(uses: &str) -> String {
    uses.split('@').next().unwrap_or_default().to_ascii_lowercase()
}

pub(crate) fn mints_run(run: &str) -> bool {
    invoked(run).iter().any(|call| match call {
        Invoked::Command(words) => {
            words.iter().any(|word| word == APP_TOKEN) && !PRINTERS.contains(&words[0].as_str())
        }
        Invoked::Opaque(words) => words.iter().any(|word| word == APP_TOKEN),
    })
}

pub(crate) fn mints_uses(uses: &str) -> bool {
    action_name(uses) == APP_TOKEN_ACTION
}

pub(crate) fn may_mint_uses(uses: &str) -> bool {
    !NON_MINTING_USES.contains(&action_name(uses).as_str())
}

pub(crate) fn mints_a_token(step: &Value) -> bool {
    step["run"].as_str().is_some_and(mints_run) || step["uses"].as_str().is_some_and(may_mint_uses)
}

pub(crate) fn exports_runtime(step: &Value) -> bool {
    step.to_string().contains(RUNTIME_TOKEN)
}

pub(crate) fn holds_runtime_token(scope: &Value) -> bool {
    scope.to_string().to_ascii_uppercase().contains(RUNTIME_TOKEN)
}

fn helper_words(run: &str) -> Option<Vec<String>> {
    let calls = invoked(run);
    let [call] = calls.as_slice() else {
        return None;
    };
    let (words, reach) = match call {
        Invoked::Command(words) => (words, 1),
        Invoked::Opaque(words) => (words, 2),
    };
    let at = words.iter().take(reach).position(|word| names_helper(word))?;
    Some(words[at + 1..].to_vec())
}

pub(crate) fn changes_workspace(step: &Value) -> bool {
    let Some(run) = step["run"].as_str().filter(|_| step["uses"].is_null()) else {
        return true;
    };
    let Some(words) = helper_words(run).filter(|_| !run.contains(['>', '<'])) else {
        return true;
    };
    !NON_WRITING
        .iter()
        .any(|prefix| words.len() >= prefix.len() && words.iter().zip(prefix.iter()).all(|(word, part)| word == part))
}

pub(crate) fn revoke_condition(token: &str) -> String {
    format!("${{{{ always() && steps.{token}.outputs.token != '' }}}}")
}

pub(crate) fn revokes_by_form(step: &Value, token: &str) -> bool {
    step["if"] == revoke_condition(token)
}

pub(crate) fn names_revoke(step: &Value) -> bool {
    step["run"].as_str().is_some_and(|run| {
        invoked(run).iter().any(|call| {
            let (Invoked::Command(words) | Invoked::Opaque(words)) = call;
            words.iter().any(|word| word == "revoke-token")
        })
    })
}

pub(crate) fn is_the_revoke_of(step: &Value, token: &str) -> bool {
    let Some(map) = step.as_object() else {
        return false;
    };
    let env = json!({
        "VELNOR_API_URL": "${{ github.api_url }}",
        "VELNOR_APP_TOKEN": format!("${{{{ steps.{token}.outputs.token }}}}"),
    });
    map.keys().all(|key| REVOKE_KEYS.contains(&key.as_str()))
        && revokes_by_form(step, token)
        && step["run"].as_str().is_some_and(|run| REVOKE_RUNS.contains(&run))
        && step["env"] == env
        && step["continue-on-error"] == json!(true)
}

pub(crate) fn is_revoke_form(condition: &str) -> bool {
    revoked_token(condition).is_some()
}

pub(crate) fn revoked_token(condition: &str) -> Option<&str> {
    condition
        .strip_prefix("${{ always() && steps.")
        .and_then(|rest| rest.strip_suffix(".outputs.token != '' }}"))
        .filter(|token| !token.is_empty() && !token.contains(['.', ' ', '\'']))
}
