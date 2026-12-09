// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_render::{
    FAMILY_CHECK_RUN, INSTALL_LAUNCHER, INSTALL_LAUNCHER_RUN, INSTALL_TOOLS, LAUNCHER,
    MBX_PRIVATE_RUN, PRIVILEGED_SHELL, RESOLVE_TOOLS_RUN, SAME_COMMIT_RUN, SOURCES_LOCKS_RUN,
    private_mbx_store_run,
};

pub(crate) const CHECKOUT: &str = "actions/checkout";
pub(crate) const PRODUCER: &str = "private-sources";
const APP_TOKEN: &str = "actions/create-github-app-token";
const SETUP_HELPER: &str = "tailrocks/velnor-new/actions/setup-velnor";
const CACHE_ACTIONS: [&str; 2] = ["actions/cache/restore", "actions/cache/save"];
const HELPER_WORDS: [&str; 2] = ["velnor-ci ", ". \"$VELNOR_EXEC\" "];
const FORBIDDEN_ENV: [&str; 3] = ["path", "bash_env", "velnor_exec"];

pub(crate) fn steps(job: &Value) -> &[Value] {
    job["steps"].as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn uses(step: &Value, action: &str) -> bool {
    step["uses"]
        .as_str()
        .is_some_and(|used| used.split('@').next() == Some(action))
}

fn plain_run(run: &str) -> bool {
    !run.contains(['\n', ';', '&', '|', '`'])
        && !["$(", "<(", ">("].iter().any(|word| run.contains(word))
}

pub(crate) fn helper_command(step: &Value, subcommands: &[&str]) -> bool {
    step["run"].as_str().is_some_and(|run| {
        plain_run(run)
            && HELPER_WORDS.iter().any(|word| {
                subcommands
                    .iter()
                    .any(|subcommand| run.starts_with(&format!("{word}{subcommand}")))
            })
    })
}

pub(crate) fn mints(step: &Value) -> bool {
    uses(step, APP_TOKEN) || helper_command(step, &["app-token "])
}

pub(crate) fn fetches(step: &Value) -> bool {
    helper_command(step, &["fetch "])
}

pub(crate) fn cache_helper(step: &Value) -> bool {
    CACHE_ACTIONS.iter().any(|action| uses(step, action))
}

fn env_keys_are(step: &Value, keys: &[&str]) -> bool {
    step["env"].as_object().is_some_and(|env| {
        env.len() == keys.len() && keys.iter().all(|key| env.contains_key(*key))
    })
}

fn env_is(step: &Value, key: &str, value: &str) -> bool {
    step["env"][key].as_str() == Some(value)
}

fn generated_run(job: &str, step: &Value, run: &str) -> bool {
    [MBX_PRIVATE_RUN, SAME_COMMIT_RUN, FAMILY_CHECK_RUN, SOURCES_LOCKS_RUN].contains(&run)
        || run == private_mbx_store_run(job)
        || (run == RESOLVE_TOOLS_RUN
            && env_keys_are(step, &["VELNOR_HELPER_INSTALL_TOOLS"])
            && env_is(step, "VELNOR_HELPER_INSTALL_TOOLS", INSTALL_TOOLS))
        || (run == INSTALL_LAUNCHER_RUN
            && env_keys_are(
                step,
                &[
                    "VELNOR_HELPER_INSTALL_LAUNCHER",
                    "VELNOR_HELPER_LAUNCHER",
                    "VELNOR_HELPER_SHA256",
                ],
            )
            && env_is(step, "VELNOR_HELPER_INSTALL_LAUNCHER", INSTALL_LAUNCHER)
            && env_is(step, "VELNOR_HELPER_LAUNCHER", LAUNCHER))
}

pub(crate) fn trusted(job: &str, step: &Value) -> bool {
    if step.get("uses").is_some() {
        return [CHECKOUT, SETUP_HELPER, APP_TOKEN]
            .iter()
            .any(|action| uses(step, action))
            || cache_helper(step);
    }
    step["run"]
        .as_str()
        .is_some_and(|run| helper_command(step, &[""]) || generated_run(job, step, run))
}

fn forbidden_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    FORBIDDEN_ENV.contains(&key.as_str()) || key.starts_with("bash_func_")
}

fn env_is_safe(level: &Value) -> bool {
    level.get("env").is_none_or(|env| {
        env.as_object()
            .is_some_and(|map| !map.keys().any(|key| forbidden_key(key)))
    })
}

fn effective_shell<'a>(workflow: &'a Value, job: &'a Value, step: &'a Value) -> Option<&'a str> {
    [step, &job["defaults"]["run"], &workflow["defaults"]["run"]]
        .into_iter()
        .find_map(|level| level["shell"].as_str())
}

fn writes_environment_files(step: &Value) -> bool {
    let text = step.to_string().to_ascii_uppercase();
    text.contains("GITHUB_ENV") || text.contains("GITHUB_PATH")
}

pub(crate) fn token_job_is_pinned(workflow: &Value, id: &str, job: &Value) -> Result<(), String> {
    if job.get("container").is_some() || job.get("services").is_some() {
        return Err(format!("{id} has a container or services"));
    }
    let steps = steps(job);
    if ![workflow, job].into_iter().chain(steps).all(env_is_safe) {
        return Err(format!("{id}: an env reaches PATH, BASH_ENV, VELNOR_EXEC or BASH_FUNC_*"));
    }
    if let Some(step) = steps.iter().find(|step| {
        step.get("run").is_some() && effective_shell(workflow, job, step) != Some(PRIVILEGED_SHELL)
    }) {
        return Err(format!("{id}: the shell of {} is not {PRIVILEGED_SHELL}", step["name"]));
    }
    let first = steps
        .iter()
        .position(mints)
        .ok_or_else(|| format!("{id}: no step mints a token"))?;
    if let Some(step) = steps[..first].iter().find(|step| !trusted(id, step)) {
        return Err(format!("{id}: {} runs before the first mint", step["name"]));
    }
    match steps
        .iter()
        .find(|step| step.get("run").is_some() && writes_environment_files(step) && !trusted(id, step))
    {
        Some(step) => Err(format!("{id}: {} writes GITHUB_ENV or GITHUB_PATH", step["name"])),
        None => Ok(()),
    }
}

pub(crate) fn pinned_token_jobs(workflow: &Value) -> Result<(), String> {
    let jobs = workflow["jobs"].as_object().ok_or("no jobs")?;
    for (id, job) in jobs {
        if id == PRODUCER || (id.starts_with("build-") && steps(job).iter().any(mints)) {
            token_job_is_pinned(workflow, id, job)?;
        }
    }
    Ok(())
}
