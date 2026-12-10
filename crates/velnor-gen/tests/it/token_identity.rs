// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_render::APP_TOKEN_ACTION;
use velnor_workflows::{Invoked, invoked};

const RUNTIME_TOKEN: &str = "ACTIONS_RUNTIME_TOKEN";
const WORKSPACE_ACTIONS: [&str; 1] = ["actions/checkout"];

fn names_helper(word: &str) -> bool {
    word.rsplit('/').next() == Some("velnor-ci") || word.contains("VELNOR_EXEC")
}

pub(crate) fn mints_run(run: &str) -> bool {
    invoked(run).iter().any(|call| {
        let (Invoked::Command(words) | Invoked::Opaque(words)) = call;
        words
            .windows(2)
            .any(|pair| pair[1] == "app-token" && names_helper(&pair[0]))
    })
}

pub(crate) fn mints_uses(uses: &str) -> bool {
    uses.split('@').next() == Some(APP_TOKEN_ACTION)
}

pub(crate) fn mints_a_token(step: &Value) -> bool {
    step["run"].as_str().is_some_and(mints_run) || step["uses"].as_str().is_some_and(mints_uses)
}

pub(crate) fn exports_runtime(step: &Value) -> bool {
    step.to_string().contains(RUNTIME_TOKEN)
}

pub(crate) fn changes_workspace(step: &Value) -> bool {
    step["uses"]
        .as_str()
        .is_some_and(|uses| WORKSPACE_ACTIONS.contains(&uses.split('@').next().unwrap_or_default()))
}

pub(crate) fn revoke_condition(token: &str) -> String {
    format!("${{{{ always() && steps.{token}.outputs.token != '' }}}}")
}

pub(crate) fn revokes_by_form(step: &Value, token: &str) -> bool {
    step["if"] == revoke_condition(token)
}

pub(crate) fn is_revoke_form(condition: &str) -> bool {
    condition
        .strip_prefix("${{ always() && steps.")
        .and_then(|rest| rest.strip_suffix(".outputs.token != '' }}"))
        .is_some_and(|token| !token.is_empty() && !token.contains(['.', ' ', '\'']))
}
