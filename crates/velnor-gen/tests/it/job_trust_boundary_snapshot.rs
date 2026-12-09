// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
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

fn closure<'a>(workflow: &'a Value, job_id: &'a str) -> Option<BTreeSet<&'a str>> {
    let mut seen = BTreeSet::new();
    let mut pending = vec![job_id];
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let job = workflow["jobs"].get(id).filter(|job| job.is_object())?;
        pending.extend(needed_jobs(job)?);
    }
    Some(seen)
}

pub(crate) fn snapshot_of(workflow: &Value, job_id: &str) -> Option<Value> {
    let mut top = workflow.as_object()?.clone();
    top.remove("jobs");
    let jobs = closure(workflow, job_id)?
        .into_iter()
        .map(|id| (id.to_owned(), workflow["jobs"][id].clone()))
        .collect::<Map<_, _>>();
    Some(json!({"workflow": top, "jobs": jobs}))
}

thread_local! {
    static PARSED: RefCell<HashMap<String, Value>> = RefCell::new(HashMap::new());
}

fn parsed(text: String) -> Option<Value> {
    PARSED.with_borrow_mut(|cache| {
        if let Some(value) = cache.get(&text) {
            return Some(value.clone());
        }
        let value = serde_json::from_str::<Value>(&text).ok()?;
        cache.insert(text, value.clone());
        Some(value)
    })
}

fn equals_snapshot(workflow: &Value, job_id: &str, expected: &Value) -> bool {
    let (Some(top), Some(jobs), Some(actual), Some(ids)) = (
        expected["workflow"].as_object(),
        expected["jobs"].as_object(),
        workflow.as_object(),
        closure(workflow, job_id),
    ) else {
        return false;
    };
    ids.len() == jobs.len()
        && actual.len() == top.len() + 1
        && top.iter().all(|(key, value)| actual.get(key) == Some(value))
        && jobs.iter().all(|(id, job)| ids.contains(id.as_str()) && workflow["jobs"].get(id) == Some(job))
}

pub(crate) fn matches_snapshot(workflow: &Value, entry: &Exception, dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(snapshot_name(entry)))
        .ok()
        .and_then(parsed)
        .is_some_and(|expected| equals_snapshot(workflow, entry.job, &expected))
}

pub(crate) fn update_snapshots(
    _goldens: Option<&std::ffi::OsStr>,
    snapshots: Option<&std::ffi::OsStr>,
) -> bool {
    crate::golden::update_requested(snapshots)
}
