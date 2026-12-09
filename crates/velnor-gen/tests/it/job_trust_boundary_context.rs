// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

pub(crate) fn unsafe_execution_context(step: &Value, job: &Value, workflow: &Value) -> bool {
    // An expression-valued `env` can inject any variable, so it is never a safe context.
    if [step, job, workflow]
        .iter()
        .any(|value| !value["env"].is_null() && !value["env"].is_object())
    {
        return true;
    }
    let executable = step["run"].is_string() || step["uses"].is_string();
    if executable
        && (!job["container"].is_null()
            || helper_override(step, job, workflow)
            || [step, job, workflow].iter().any(|value| {
                [
                    "BASH_ENV",
                    "ENV",
                    "LD_PRELOAD",
                    "DYLD_INSERT_LIBRARIES",
                    "NODE_OPTIONS",
                    "PATH",
                    "PERL5OPT",
                    "PERL5LIB",
                ]
                .iter()
                .any(|key| !value["env"][*key].is_null())
            }))
    {
        return true;
    }
    if !step["run"].is_string() {
        return false;
    }
    if step["run"]
        .as_str()
        .is_some_and(|run| run.starts_with("tar "))
        && [step, job, workflow].iter().any(|value| {
            value["env"]
                .as_object()
                .is_some_and(|env| env.contains_key("TAR_OPTIONS"))
        })
    {
        return true;
    }
    let shell = [
        &step["shell"],
        &job["defaults"]["run"]["shell"],
        &workflow["defaults"]["run"]["shell"],
    ]
    .into_iter()
    .find(|shell| !shell.is_null());
    shell.is_some_and(|shell| !matches!(shell.as_str(), Some("bash" | "sh" | "bash -p {0}")))
        || [step, job, workflow]
            .iter()
            .any(|value| !value["env"]["VELNOR_EXEC"].is_null())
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
