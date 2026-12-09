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

thread_local! {
    // Parsed snapshots by file text, so the mutation test does not parse one per case.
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

// Every job of the snapshot (the publish job and its producers) must equal the
// workflow's job of the same id, and the remaining top-level keys must be equal.
// A closed snapshot (the drift test builds it with `snapshot_of`) makes this the
// same comparison as `snapshot_of(workflow, job) == expected`, without the clone.
fn equals_snapshot(workflow: &Value, job_id: &str, expected: &Value) -> bool {
    let (Some(top), Some(jobs), Some(actual)) = (
        expected["workflow"].as_object(),
        expected["jobs"].as_object(),
        workflow.as_object(),
    ) else {
        return false;
    };
    jobs.contains_key(job_id)
        && actual.len() == top.len() + 1
        && top.iter().all(|(key, value)| actual.get(key) == Some(value))
        && jobs.iter().all(|(id, job)| workflow["jobs"].get(id) == Some(job))
}

pub(crate) fn matches_snapshot(workflow: &Value, entry: &Exception, dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(snapshot_name(entry)))
        .ok()
        .and_then(parsed)
        .is_some_and(|expected| equals_snapshot(workflow, entry.job, &expected))
}

// Snapshots are rewritten only by their own switch, so a snapshot change is its own
// diff and never rides along with a golden update.
pub(crate) fn update_snapshots(
    goldens: Option<&std::ffi::OsStr>,
    snapshots: Option<&std::ffi::OsStr>,
) -> bool {
    let _ = snapshots;
    crate::golden::update_requested(goldens)
}
