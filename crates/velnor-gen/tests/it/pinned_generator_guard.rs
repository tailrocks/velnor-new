// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::io_trust_window::SNAPSHOT_DIR;

const JOB: &str = "pinned-generator";
const INHERITED: [&str; 5] = ["on", "env", "defaults", "permissions", "concurrency"];

pub(crate) fn pinned_snapshot(workflow: &Value) -> Value {
    let job = &workflow["jobs"][JOB];
    let mut meta = job.clone();
    if let Some(map) = meta.as_object_mut() {
        map.remove("steps");
    }
    let inherited: Map<String, Value> = INHERITED
        .iter()
        .filter(|key| !workflow[**key].is_null())
        .map(|key| ((*key).to_owned(), workflow[*key].clone()))
        .collect();
    json!({"jobs": {JOB: {"job": meta, "steps": job["steps"]}}, "workflow": inherited})
}

pub(crate) fn pinned_generator_gaps(workflow: &Value) -> Vec<String> {
    if !workflow["jobs"][JOB].is_object() {
        return vec![format!("job {JOB} is missing")];
    }
    let path = Path::new(SNAPSHOT_DIR).join(format!("{JOB}.json"));
    let committed: Value = match fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string())) {
        Ok(value) => value,
        Err(error) => return vec![format!("the committed snapshot of the job {JOB} cannot be read: {}: {error}", path.display())],
    };
    let have = pinned_snapshot(workflow);
    let mut gaps = Vec::new();
    for (part, label) in [("job", "keys"), ("steps", "steps")] {
        if committed["jobs"][JOB][part] != have["jobs"][JOB][part] {
            gaps.push(format!("the {label} of the job {JOB} differ from the committed snapshot"));
        }
    }
    let keys: BTreeSet<&String> = [&committed, &have]
        .iter()
        .flat_map(|snapshot| snapshot["workflow"].as_object().into_iter().flat_map(Map::keys))
        .collect();
    for key in keys {
        if committed["workflow"][key] != have["workflow"][key] {
            gaps.push(format!("workflow {key} differs from the committed snapshot of the job {JOB}"));
        }
    }
    gaps
}

pub(crate) fn committed() -> Result<String, std::io::Error> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::read_to_string(root.join(".github/workflows/repository-checks.yml"))
}
