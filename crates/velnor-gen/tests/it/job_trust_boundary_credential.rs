// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::job_trust_boundary_prelude::code_before_steps;
use crate::job_trust_boundary_helpers::{calls_repository_workflow, steps_with_code, token_reference, value_references_secret};

pub(crate) const WRITE_VIOLATION: &str = "runs repository code in a job that holds a write permission";

/// The permissions a job runs with: its own, else the workflow's. Absent at both levels is the repository default,
/// which is `write` (the live setting `default_workflow_permissions: write`), so absence is a write grant.
pub(crate) fn holds_a_write_permission(job: &Value, workflow: &Value) -> bool {
    let permissions = if job["permissions"].is_null() { &workflow["permissions"] } else { &job["permissions"] };
    match permissions {
        Value::String(value) => value != "read-all",
        Value::Object(scopes) => scopes.values().any(|scope| scope != "read" && scope != "none"),
        _ => true,
    }
}

pub(crate) fn write_job_violations(workflow: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let parsed: Value = crate::yaml_tree::document(workflow)?;
    let mut found = Vec::new();
    for (id, job) in parsed["jobs"].as_object().ok_or("jobs")? {
        if !holds_a_write_permission(job, &parsed) {
            continue;
        }
        if calls_repository_workflow(job) {
            found.push(format!("{id}: reusable workflow {WRITE_VIOLATION}"));
        }
        for code in code_before_steps(id, job, &parsed) {
            found.push(format!("{id}: {code} {WRITE_VIOLATION}"));
        }
        for (step, runs_code) in steps_with_code(job, &parsed) {
            if runs_code {
                found.push(format!("{id}: {} {WRITE_VIOLATION}", step["name"]));
            }
        }
    }
    Ok(found)
}

pub(crate) fn references_a_secret(job: &Value, workflow: &Value) -> bool {
    value_references_secret(&workflow["env"]) || value_references_secret(job) || job["secrets"] == "inherit"
}

/// A job that references a token: the workflow or job `env`, `services` or `container`, or the `env`, `with` or
/// `run` of any step. Blank values are not references (`token_reference` strips them).
pub(crate) fn references_a_token(job: &Value, workflow: &Value) -> bool {
    token_reference(&workflow["env"])
        || ["env", "services", "container"].iter().any(|key| token_reference(&job[*key]))
        || job["steps"].as_array().into_iter().flatten().any(|step| ["env", "with", "run"].iter().any(|key| token_reference(&step[*key])))
}

fn env_text(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

fn unreviewed_env(env: &Value, found: &mut Vec<String>, id: &str) {
    let reviewed = job_envs();
    match env {
        Value::Null => {}
        Value::Object(entries) => {
            for (name, value) in entries {
                let text = env_text(value);
                if !text.is_empty() && !value.is_null() && !reviewed.contains(&(name.as_str(), text.as_str())) {
                    found.push(format!("{id}: env {name}={text} is not a reviewed credentialed-job env"));
                }
            }
        }
        other => found.push(format!("{id}: env {}={} is not a reviewed credentialed-job env", "(whole map)", env_text(other))),
    }
}

pub(crate) fn credential_env_violations(workflow: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let parsed: Value = crate::yaml_tree::document(workflow)?;
    let mut found = Vec::new();
    for (id, job) in parsed["jobs"].as_object().ok_or("jobs")? {
        if holds_a_write_permission(job, &parsed) || references_a_secret(job, &parsed) || references_a_token(job, &parsed) {
            unreviewed_env(&parsed["env"], &mut found, id);
            unreviewed_env(&job["env"], &mut found, id);
        }
    }
    Ok(found)
}

pub(crate) fn job_envs() -> Vec<(&'static str, &'static str)> {
    include_str!("../data/job-trust/job_envs.txt")
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .collect()
}
