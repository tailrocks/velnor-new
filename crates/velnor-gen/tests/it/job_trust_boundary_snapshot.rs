// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::job_trust_boundary_exceptions::Exception;

pub(crate) const SNAPSHOT_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/job_trust_snapshots");

pub(crate) fn snapshot_name(entry: &Exception) -> String {
    format!("{}--{}.json", entry.workflow.replace('/', "--"), entry.job)
}

fn needed_jobs(job: &Value) -> Option<Vec<&str>> {
    match &job["needs"] {
        Value::Null => Some(Vec::new()),
        Value::String(id) => Some(vec![id.as_str()]),
        Value::Array(ids) => ids.iter().map(Value::as_str).collect(),
        _ => None,
    }
}

// The publish job, every job it reaches through `needs` (transitively), and the
// workflow keys the job inherits. A producer's output can change what the publish
// job runs, so the producers are part of what the exception vouches for.
pub(crate) fn snapshot_of(workflow: &Value, job_id: &str) -> Option<Value> {
    let mut top = workflow.as_object()?.clone();
    top.remove("jobs");
    let mut jobs = Map::new();
    let mut pending = vec![job_id.to_owned()];
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let job = workflow["jobs"].get(&id).filter(|job| job.is_object())?;
        pending.extend(needed_jobs(job)?.into_iter().map(str::to_owned));
        jobs.insert(id, job.clone());
    }
    Some(json!({"workflow": top, "jobs": jobs}))
}

pub(crate) fn matches_snapshot(workflow: &Value, entry: &Exception, _dir: &Path) -> bool {
    let job = &workflow["jobs"][entry.job];
    job["steps"].as_array().is_some_and(|steps| {
        steps.iter().any(|step| step["name"] == entry.step && crate::job_trust_boundary_exception_guards::image_publish_guard(step))
    }) && crate::job_trust_boundary_exception_guards::image_publish_job_is_clean(job, workflow)
}
