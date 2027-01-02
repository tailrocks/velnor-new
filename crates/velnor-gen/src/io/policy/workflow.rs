// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_model::RepoPath;
use velnor_render::{
    argv_oxc_threads_over_cap, argv_runs_oxc, argv_sets_sccache, gitleaks_unhardened,
    mentions_prettier, merge_env, runs_oxc, shell_commands,
};

use super::{Error, check_env_entries, check_oxc_env, refuse};

const MAX_TIMEOUT_MINUTES: u64 = 1440;

fn value_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn env_entries(env: Option<&Value>) -> Vec<(String, String)> {
    let Some(entries) = env.and_then(Value::as_object) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|(key, value)| value_text(value).map(|text| (key.clone(), text)))
        .collect()
}

fn is_caller_job(job: &Value) -> bool {
    job.get("uses").and_then(Value::as_str).is_some()
}

fn check_timeout(path: &RepoPath, job_id: &str, job: &Value) -> Result<(), Error> {
    let Some(minutes) = job.get("timeout-minutes") else {
        return Err(refuse(format!(
            "{path} job {job_id} has no timeout-minutes; set an explicit timeout between 1 and {MAX_TIMEOUT_MINUTES}"
        )));
    };
    let valid = minutes
        .as_u64()
        .is_some_and(|minutes| (1..=MAX_TIMEOUT_MINUTES).contains(&minutes));
    if !valid {
        return Err(refuse(format!(
            "{path} job {job_id} timeout-minutes is {minutes}; set an explicit timeout between 1 and {MAX_TIMEOUT_MINUTES}"
        )));
    }
    Ok(())
}

fn check_step_timeout(path: &RepoPath, job_id: &str, step: &Value) -> Result<(), Error> {
    let Some(minutes) = step.get("timeout-minutes") else {
        return Ok(());
    };
    let valid = minutes
        .as_u64()
        .is_some_and(|minutes| (1..=MAX_TIMEOUT_MINUTES).contains(&minutes));
    if !valid {
        return Err(refuse(format!(
            "{path} job {job_id} step timeout-minutes is {minutes}; set a timeout between 1 and {MAX_TIMEOUT_MINUTES}"
        )));
    }
    Ok(())
}

fn check_step(
    path: &RepoPath,
    job_id: &str,
    step: &Value,
    base: &[(String, String)],
    job_runs_oxc: bool,
    threads: u16,
) -> Result<(), Error> {
    check_step_timeout(path, job_id, step)?;
    let step_env = env_entries(step.get("env"));
    check_env_entries(&format!("{path} job {job_id} step env"), &step_env, threads)?;
    let Some(run) = step.get("run").and_then(Value::as_str) else {
        return Ok(());
    };
    let step_base = merge_env(base, &step_env);
    let gitleaks_unhardened = gitleaks_unhardened(run);
    let mut exported: Vec<(String, String)> = Vec::new();
    for command in shell_commands(run) {
        check_env_entries(
            &format!("{path} job {job_id} step env"),
            &command.env,
            threads,
        )?;
        let inline = merge_env(&exported, &command.env);
        let effective = merge_env(&step_base, &inline);
        let line = command.argv.join(" ");
        let context = format!("{path} job {job_id}");
        if command.argv.iter().any(|argument| {
            argument.to_ascii_lowercase().contains("rustc_wrapper")
                && argument.to_ascii_lowercase().contains("sccache")
        }) || argv_sets_sccache(&command.argv)
        {
            return Err(refuse(format!(
                "{context} sets RUSTC_WRAPPER=sccache; RUSTC_WRAPPER=sccache is forbidden because mbx defers to an external wrapper and bypasses its cache"
            )));
        }
        if mentions_prettier(&line) {
            return Err(refuse(format!(
                "{context} runs prettier; the formatter is oxfmt"
            )));
        }
        if gitleaks_unhardened {
            return Err(refuse(format!(
                "{context} runs gitleaks without --ignore-gitleaks-allow or as a diff-only scan"
            )));
        }
        if job_runs_oxc && argv_runs_oxc(&command.argv) {
            check_oxc_env(&context, &effective, threads)?;
            if let Some(value) = argv_oxc_threads_over_cap(&command.argv, threads) {
                return Err(refuse(format!(
                    "{context} requests {value} oxlint/tsrs threads, above the configured cap of {threads}"
                )));
            }
        }
        if command.exported {
            exported = merge_env(&exported, &command.env);
        }
    }
    Ok(())
}

pub(super) fn check_workflow(path: &RepoPath, content: &str, threads: u16) -> Result<(), Error> {
    let Some(document) = crate::workflow_triggers::parse_workflow(content) else {
        return check_unparsed(path, content);
    };
    let workflow_env = env_entries(document.get("env"));
    check_env_entries(&format!("{path} env"), &workflow_env, threads)?;
    let Some(jobs) = document.get("jobs").and_then(Value::as_object) else {
        return Ok(());
    };
    for (job_id, job) in jobs {
        if !is_caller_job(job) {
            check_timeout(path, job_id, job)?;
        }
        let job_env = env_entries(job.get("env"));
        check_env_entries(&format!("{path} job {job_id} env"), &job_env, threads)?;
        let base = merge_env(&workflow_env, &job_env);
        let steps: Vec<&Value> = job
            .get("steps")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .collect();
        let job_runs_oxc = steps.iter().any(|step| {
            step.get("run")
                .and_then(Value::as_str)
                .is_some_and(runs_oxc)
        });
        for step in steps {
            check_step(path, job_id, step, &base, job_runs_oxc, threads)?;
        }
    }
    Ok(())
}

fn check_unparsed(path: &RepoPath, content: &str) -> Result<(), Error> {
    for (number, line) in content.lines().enumerate() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("rustc_wrapper") && lower.contains("sccache") {
            return Err(refuse(format!(
                "{path}:{} sets RUSTC_WRAPPER=sccache; RUSTC_WRAPPER=sccache is forbidden because mbx defers to an external wrapper and bypasses its cache",
                number + 1
            )));
        }
        if line.contains("MBX_LINKER_DEFAULT") {
            return Err(refuse(format!(
                "{path}:{} sets MBX_LINKER_DEFAULT; mbx 2.7.1 ignores it, use MBX_LINKER",
                number + 1
            )));
        }
        if mentions_prettier(line) {
            return Err(refuse(format!(
                "{path}:{} runs prettier; the formatter is oxfmt",
                number + 1
            )));
        }
        if gitleaks_unhardened(line) {
            return Err(refuse(format!(
                "{path}:{} runs gitleaks without --ignore-gitleaks-allow or as a diff-only scan",
                number + 1
            )));
        }
    }
    Ok(())
}
