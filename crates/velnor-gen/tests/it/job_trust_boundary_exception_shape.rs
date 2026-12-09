// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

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

/// The shell scripts a job's commands run: every word of a `run` that ends in `.sh`, by the path as written,
/// with the SHA-256 of that file under the repository root. A script that is not in the repository records
/// `missing`, and one whose path is built at run time (a `$` in it) records `unresolvable`, so a job that runs
/// one never matches a reviewed shape unless the shape says so.
fn script_digests(job: &Value, root: &Path) -> Map<String, Value> {
    let words = job["steps"].as_array().into_iter().flatten().filter_map(|step| step["run"].as_str()).flat_map(str::split_whitespace);
    words
        .map(|word| word.trim_matches(['"', '\'', ';']))
        .filter(|word| Path::new(word).extension().is_some_and(|extension| extension.eq_ignore_ascii_case("sh")))
        .map(|word| {
            let digest = if word.contains('$') {
                "unresolvable".to_owned()
            } else {
                fs::read(root.join(word.trim_start_matches("./"))).map_or_else(|_| "missing".to_owned(), |bytes| velnor_model::sha256_hex(&bytes))
            };
            (word.to_owned(), Value::String(digest))
        })
        .collect()
}

/// The whole job: the workflow header (every key but `jobs`), the job with all its steps, its producers, and the
/// digest of every script it runs, read from the repository root.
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
        "scripts": script_digests(&workflow["jobs"][entry.job], &crate::job_trust_boundary_view::script_root()),
        "workflow": header,
        "job": workflow["jobs"][entry.job].clone(),
    })
}

pub(crate) fn the_shape_matches(workflow: &Value, entry: &Exception) -> bool {
    expected_shape(entry).is_some_and(|expected| actual_shape(workflow, entry) == expected)
}
