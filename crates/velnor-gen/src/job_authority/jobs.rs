// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use velnor_model::{JobAuthorityRouting, RepoPath};
use velnor_workflows::reads_secret_in_value;

use super::{JobAuthorityError, inventory::Job, limits, triggers};
use crate::workflow_triggers::parse_workflow;

pub(super) fn inventory_jobs(
    path: &RepoPath,
    text: &str,
    default_branch: &str,
    routing: JobAuthorityRouting,
) -> Result<(Vec<Job>, Vec<String>), JobAuthorityError> {
    let fail = |reason: String| JobAuthorityError::Workflow(path.clone(), reason);
    let document = parse_workflow(text).ok_or_else(|| fail("is not readable YAML".to_owned()))?;
    let on = document
        .get("on")
        .ok_or_else(|| fail("has no `on` key".to_owned()))?;
    let contexts = triggers::contexts(on, default_branch).map_err(&fail)?;
    limits::workflow(path, &contexts)?;
    let declared = jobs_of(&document).map_err(&fail)?;
    let workflow_permissions = document.get("permissions");
    let workflow_reads_secret = document.get("env").is_some_and(reads_secret_in_value);
    let mut jobs = Vec::new();
    let mut omitted = Vec::new();
    let uncovered = triggers::uncovered(on);
    if !uncovered.is_empty() {
        omitted.push(format!(
            "job-authority: {path} also triggers on {}, which the inventory does not cover; the host refuses those runs",
            uncovered.join(" and ")
        ));
    }
    for (key, job) in declared {
        if job.get("uses").is_some() {
            return Err(fail(format!("job {key} calls a reusable workflow")));
        }
        let needs = needs_of(job);
        limits::job(path, key, &needs)?;
        let permissions = permissions_of(job.get("permissions").or(workflow_permissions))
            .map_err(|reason| fail(format!("job {key}: {reason}")))?;
        if needs_publication_authority(job, &permissions, workflow_reads_secret) {
            omitted.push(format!(
                "job-authority: {path} job {key} is left out of the inventory: it writes, uses secrets or names an environment, which the verification role refuses"
            ));
            continue;
        }
        if routing == JobAuthorityRouting::On && plain_label(job) {
            omitted.push(format!(
                "job-authority: {path} job {key} is left out of the inventory: it runs on a GitHub-hosted label, which the host is never offered"
            ));
            continue;
        }
        jobs.push(Job::verification(path, key, &contexts, permissions, needs));
    }
    Ok((jobs, omitted))
}

fn jobs_of(document: &Value) -> Result<BTreeMap<&str, &Value>, String> {
    document
        .get("jobs")
        .and_then(Value::as_object)
        .map(|jobs| jobs.iter().map(|(key, job)| (key.as_str(), job)).collect())
        .ok_or_else(|| "has no `jobs` mapping".to_owned())
}

fn permissions_of(value: Option<&Value>) -> Result<BTreeMap<String, String>, String> {
    let declared = value
        .and_then(Value::as_object)
        .ok_or("declares no permissions mapping")?;
    declared
        .iter()
        .map(|(name, level)| match level.as_str() {
            Some(level @ ("none" | "read" | "write")) => Ok((name.clone(), level.to_owned())),
            _ => Err(format!("permission {name} is not none, read or write")),
        })
        .collect()
}

fn needs_publication_authority(
    job: &Value,
    permissions: &BTreeMap<String, String>,
    workflow_reads_secret: bool,
) -> bool {
    workflow_reads_secret
        || permissions.values().any(|level| level == "write")
        || job.get("environment").is_some()
        || reads_secret_in_value(job)
}

fn needs_of(job: &Value) -> Vec<String> {
    let mut needs: Vec<String> = match job.get("needs") {
        Some(Value::String(name)) => vec![name.clone()],
        Some(Value::Array(names)) => names
            .iter()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    };
    needs.sort();
    needs.dedup();
    needs
}

fn plain_label(job: &Value) -> bool {
    job.get("runs-on")
        .and_then(Value::as_str)
        .is_some_and(|label| !label.contains("${{"))
}

pub(super) fn hosted_keys(text: &str) -> Option<BTreeSet<String>> {
    let document = parse_workflow(text)?;
    if triggers::uncovered(document.get("on")?).is_empty() {
        return None;
    }
    let workflow_permissions = document.get("permissions");
    let workflow_reads_secret = document.get("env").is_some_and(reads_secret_in_value);
    let hosted = jobs_of(&document)
        .ok()?
        .into_iter()
        .filter(|(_, job)| {
            let permissions =
                permissions_of(job.get("permissions").or(workflow_permissions)).unwrap_or_default();
            needs_publication_authority(job, &permissions, workflow_reads_secret)
                || plain_label(job)
        })
        .map(|(key, _)| key.to_owned())
        .collect();
    Some(hosted)
}
