// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

pub(crate) const VIEW_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/job_trust_views");

const WORKFLOW_KEYS: [&str; 3] = ["permissions", "env", "defaults"];
const JOB_KEYS: [&str; 13] = [
    "name", "permissions", "env", "secrets", "uses", "with", "needs", "if", "container", "defaults",
    "environment", "strategy", "outputs",
];
const STEP_KEYS: [&str; 11] = [
    "name", "id", "if", "uses", "with", "run", "env", "working-directory", "shell", "continue-on-error",
    "timeout-minutes",
];

thread_local! {
    static COMMITTED: RefCell<BTreeMap<String, Option<Value>>> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) fn view_name(id: &str) -> String {
    format!("{}.json", id.replace('/', "--"))
}

fn pick(source: &Value, keys: &[&str]) -> Map<String, Value> {
    keys.iter()
        .filter(|key| !source[**key].is_null())
        .map(|key| ((*key).to_owned(), source[*key].clone()))
        .collect()
}

pub(crate) fn trust_view(workflow: &Value) -> Value {
    let mut view = pick(workflow, &WORKFLOW_KEYS);
    let mut jobs = Map::new();
    for (id, job) in workflow["jobs"].as_object().into_iter().flatten() {
        let mut job_view = pick(job, &JOB_KEYS);
        if let Some(steps) = job["steps"].as_array() {
            let steps = steps.iter().map(|step| Value::Object(pick(step, &STEP_KEYS))).collect();
            job_view.insert("steps".to_owned(), Value::Array(steps));
        }
        jobs.insert(id.clone(), Value::Object(job_view));
    }
    view.insert("jobs".to_owned(), Value::Object(jobs));
    Value::Object(view)
}

fn committed(id: &str) -> Option<Value> {
    COMMITTED.with(|cache| {
        cache
            .borrow_mut()
            .entry(id.to_owned())
            .or_insert_with(|| {
                let text = fs::read_to_string(Path::new(VIEW_DIR).join(view_name(id))).ok()?;
                serde_json::from_str(&text).ok()
            })
            .clone()
    })
}

pub(crate) fn view_matches(id: &str, workflow: &Value) -> bool {
    committed(id).is_some_and(|stored| stored == trust_view(workflow))
}
