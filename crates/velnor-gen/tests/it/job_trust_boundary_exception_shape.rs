// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::PathBuf;

use serde_json::{Map, Value};

use crate::job_trust_boundary_exceptions::Exception;

pub(crate) fn shape_path(entry: &Exception) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/job-trust/shapes")
        .join(entry.shape)
}

fn expected_shape(entry: &Exception) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(shape_path(entry)).ok()?).ok()
}

fn needs(job: &Value) -> Vec<String> {
    match &job["needs"] {
        Value::String(one) => vec![one.clone()],
        Value::Array(many) => many.iter().filter_map(|need| need.as_str().map(str::to_owned)).collect(),
        _ => Vec::new(),
    }
}

/// Every job that `job` needs, directly or through other jobs.
pub(crate) fn producers_of(workflow: &Value, job: &str) -> Map<String, Value> {
    let mut producers = Map::new();
    let mut pending = vec![job.to_owned()];
    while let Some(id) = pending.pop() {
        for need in needs(&workflow["jobs"][id.as_str()]) {
            if !producers.contains_key(&need) {
                producers.insert(need.clone(), workflow["jobs"][need.as_str()].clone());
                pending.push(need);
            }
        }
    }
    producers
}

/// The whole job: the workflow header (every key but `jobs`), the job with all its steps, and its producers.
pub(crate) fn actual_shape(workflow: &Value, entry: &Exception) -> Value {
    let header: Map<String, Value> = workflow
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| key.as_str() != "jobs")
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    serde_json::json!({
        "producers": producers_of(workflow, entry.job),
        "workflow": header,
        "job": workflow["jobs"][entry.job].clone(),
    })
}

pub(crate) fn the_shape_matches(workflow: &Value, entry: &Exception) -> bool {
    expected_shape(entry).is_some_and(|expected| actual_shape(workflow, entry) == expected)
}
