// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::job_trust_boundary_env_keys::env_is_generated;

pub(crate) fn unsafe_execution_context(step: &Value, job: &Value, workflow: &Value) -> bool {
    let executable = step["run"].is_string() || step["uses"].is_string();
    // Any env name the generator does not emit, or a non-map env, can change what a
    // generated command runs: the step counts as repository code.
    if executable
        && (!job["container"].is_null()
            || helper_override(step, job, workflow)
            || !env_is_generated(step, job, workflow))
    {
        return true;
    }
    if !step["run"].is_string() {
        return false;
    }
    let shell = [
        &step["shell"],
        &job["defaults"]["run"]["shell"],
        &workflow["defaults"]["run"]["shell"],
    ]
    .into_iter()
    .find(|shell| !shell.is_null());
    shell.is_some_and(|shell| !matches!(shell.as_str(), Some("bash" | "sh" | "bash -p {0}")))
}

fn helper_override(step: &Value, job: &Value, workflow: &Value) -> bool {
    let is_helper = |name: &str| name == "VELNOR_HELPER" || name.starts_with("VELNOR_HELPER_");
    if [job, workflow].iter().any(|value| {
        value["env"]
            .as_object()
            .is_some_and(|env| env.keys().any(|name| is_helper(name)))
    }) {
        return true;
    }
    step["env"].as_object().is_some_and(|env| {
        env.keys().any(|name| {
            if !is_helper(name) {
                return false;
            }
            let allowed = match step["run"].as_str() {
                Some("eval \"$VELNOR_HELPER_INSTALL_TOOLS\"") => {
                    name == "VELNOR_HELPER_INSTALL_TOOLS"
                }
                Some("eval \"$VELNOR_HELPER_INSTALL_LAUNCHER\"") => [
                    "VELNOR_HELPER_INSTALL_LAUNCHER",
                    "VELNOR_HELPER_LAUNCHER",
                    "VELNOR_HELPER_SHA256",
                ]
                .contains(&name.as_str()),
                _ => false,
            };
            !allowed || !crate::job_trust_boundary_scripts::safe_generated_invocation(step)
        })
    })
}
