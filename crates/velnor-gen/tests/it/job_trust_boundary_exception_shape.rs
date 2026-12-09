// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::Value;

use crate::job_trust_boundary_exceptions::{Exception, Guard};

fn expected_shape(entry: &Exception) -> Option<Value> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/job-trust/shapes")
        .join(entry.shape);
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

fn covers_the_whole_job(entry: &Exception) -> bool {
    matches!(entry.guard, Guard::BuildAssets | Guard::ImagePublish)
}

pub(crate) fn actual_shape(workflow: &Value, entry: &Exception, step: Option<&Value>) -> Value {
    let mut job = workflow["jobs"][entry.job].clone();
    if !covers_the_whole_job(entry)
        && let Some(fields) = job.as_object_mut()
    {
        fields.remove("steps");
    }
    let mut producers = serde_json::Map::new();
    if covers_the_whole_job(entry) {
        let mut pending = vec![entry.job.to_owned()];
        while let Some(id) = pending.pop() {
            let needs = match &workflow["jobs"][id.as_str()]["needs"] {
                Value::String(one) => vec![one.clone()],
                Value::Array(many) => many.iter().filter_map(|need| need.as_str().map(str::to_owned)).collect(),
                _ => Vec::new(),
            };
            for need in needs {
                if !producers.contains_key(&need) {
                    producers.insert(need.clone(), workflow["jobs"][need.as_str()].clone());
                    pending.push(need);
                }
            }
        }
    }
    let mut header = serde_json::Map::new();
    let fields: &[&str] = if covers_the_whole_job(entry) { &[] } else { &["on", "env", "defaults", "permissions"] };
    if covers_the_whole_job(entry)
        && let Some(all) = workflow.as_object()
    {
        header.extend(all.iter().filter(|(key, _)| key.as_str() != "jobs").map(|(key, value)| (key.clone(), value.clone())));
    }
    for field in fields {
        header.insert((*field).to_owned(), workflow[*field].clone());
    }
    serde_json::json!({
        "producers": producers,
        "workflow": header,
        "job": job,
        "step": step.cloned().unwrap_or(Value::Null),
    })
}

pub(crate) fn the_shape_matches(workflow: &Value, entry: &Exception) -> bool {
    let Some(expected) = expected_shape(entry) else {
        return false;
    };
    let job = &workflow["jobs"][entry.job];
    if covers_the_whole_job(entry) {
        return actual_shape(workflow, entry, None) == expected;
    }
    let mut steps = job["steps"].as_array().into_iter().flatten().filter(|step| step["name"] == entry.step);
    match (steps.next(), steps.next()) {
        (Some(step), None) => actual_shape(workflow, entry, Some(step)) == expected,
        _ => false,
    }
}
