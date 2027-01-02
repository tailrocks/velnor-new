// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! Policy checks on generated and hand-written workflow files.

use serde_json::Value;
use velnor_model::RepoPath;

use super::Error;
use super::files::{is_truthy, mentions_word};
use super::gitleaks::{diff_only_gitleaks, gitleaks_scan};
use super::refuse;

pub(super) fn check_workflow(path: &RepoPath, content: &str) -> Result<(), Error> {
    check_workflow_text(path, content)?;
    let Some(document) = crate::workflow_triggers::parse_workflow(content) else {
        return Ok(());
    };
    check_workflow_jobs(path, &document)
}

pub(super) fn check_workflow_text(path: &RepoPath, content: &str) -> Result<(), Error> {
    for (number, line) in content.lines().enumerate() {
        let code = line.split('#').next().unwrap_or_default();
        if code.contains("RUSTC_WRAPPER") && code.to_ascii_lowercase().contains("sccache") {
            return Err(refuse(format!(
                "{path}:{} sets RUSTC_WRAPPER=sccache; RUSTC_WRAPPER=sccache is forbidden because mbx defers to an external wrapper and bypasses its cache",
                number + 1
            )));
        }
        if code.contains("MBX_LINKER_DEFAULT") && !code.trim_start().starts_with('#') {
            return Err(refuse(format!(
                "{path}:{} sets MBX_LINKER_DEFAULT; mbx 2.7.1 ignores it, use MBX_LINKER",
                number + 1
            )));
        }
        if code.contains("TSRS_FAST") && line_sets_truthy(code, "TSRS_FAST") {
            return Err(refuse(format!(
                "{path}:{} sets TSRS_FAST=1; a blocking CI gate exports TSRS_FAST=0 (oxc-project/tsrs#1481)",
                number + 1
            )));
        }
        if mentions_word(code, "prettier")
            && !code.trim_start().starts_with("name:")
            && !code.trim_start().starts_with('#')
        {
            return Err(refuse(format!(
                "{path}:{} runs prettier; the formatter is oxfmt",
                number + 1
            )));
        }
    }
    Ok(())
}

fn line_sets_truthy(line: &str, key: &str) -> bool {
    let Some((_, rest)) = line.split_once(key) else {
        return false;
    };
    let value = rest
        .trim_start_matches([' ', ':', '=', '"', '\''])
        .split([' ', '"', '\'', ',', '}'])
        .next()
        .unwrap_or_default();
    is_truthy(value)
}

pub(super) fn check_workflow_jobs(path: &RepoPath, document: &Value) -> Result<(), Error> {
    let workflow_env = document.get("env");
    let Some(jobs) = document.get("jobs").and_then(Value::as_object) else {
        return Ok(());
    };
    for (job_id, job) in jobs {
        let job_env = job.get("env");
        let mut commands = Vec::new();
        for step in job
            .get("steps")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(run) = step.get("run").and_then(Value::as_str) {
                commands.push(run);
            }
        }
        for command in &commands {
            if gitleaks_scan(command)
                && (!command.contains("--ignore-gitleaks-allow") || diff_only_gitleaks(command))
            {
                return Err(refuse(format!(
                    "{path} job {job_id}: a gitleaks scan must scan the tree with --ignore-gitleaks-allow, not a diff-only scan"
                )));
            }
            if mentions_word(command, "tsrs")
                || mentions_word(command, "oxlint")
                || mentions_word(command, "oxlint-tsgolint")
            {
                for (key, expected) in [
                    ("TSRS_FAST", "0"),
                    ("OXLINT_THREADS", "4"),
                    ("RAYON_NUM_THREADS", "4"),
                ] {
                    let value = env_value(job_env, key).or_else(|| env_value(workflow_env, key));
                    if value.as_deref() != Some(expected) {
                        return Err(refuse(format!(
                            "{path} job {job_id} runs oxlint/tsrs without {key}={expected}; a blocking CI gate exports TSRS_FAST=0, OXLINT_THREADS=4 and RAYON_NUM_THREADS=4"
                        )));
                    }
                }
            }
        }
    }
    Ok(())
}

fn env_value(env: Option<&Value>, key: &str) -> Option<String> {
    let entries = env?.as_object()?;
    let entry = entries.get(key)?;
    match entry {
        Value::String(value) => Some(value.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}
