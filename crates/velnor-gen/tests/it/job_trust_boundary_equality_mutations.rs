// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::io::TestResult;
use crate::job_trust_boundary_equality::{load, publish_entries};
use crate::job_trust_boundary_exception_shape::actual_shape;
use crate::job_trust_boundary_exceptions::{Exception, guard};

fn pointers(snapshot: &Value) -> Vec<String> {
    fn walk(value: &Value, at: &str, out: &mut Vec<String>) {
        out.push(at.to_owned());
        let children: Vec<(String, &Value)> = match value {
            Value::Object(map) => map.iter().map(|(key, child)| (key.replace('~', "~0").replace('/', "~1"), child)).collect(),
            Value::Array(items) => items.iter().enumerate().map(|(i, child)| (i.to_string(), child)).collect(),
            _ => Vec::new(),
        };
        for (key, child) in children {
            walk(child, &format!("{at}/{key}"), out);
        }
    }
    let mut all = Vec::new();
    walk(snapshot, "", &mut all);
    all.iter()
        .filter(|at| !at.is_empty() && at.as_str() != "/jobs")
        .map(|at| at.strip_prefix("/workflow").map_or_else(|| at.clone(), str::to_owned))
        .collect()
}

fn variant(key: &str) -> String {
    let mut chars = key.chars();
    let first = chars.next().unwrap_or('x');
    let flipped = if first.is_uppercase() { first.to_ascii_lowercase() } else { first.to_ascii_uppercase() };
    format!("{flipped}{}", chars.as_str())
}

fn object_mutations(map: &Map<String, Value>) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for key in ["zz-added", "call", "env", "DOCKER_HOST", "Context", "BUILDX_BUILDER"] {
        let mut added = map.clone();
        added.insert(key.to_owned(), json!("x"));
        out.push((format!("add {key}"), Value::Object(added)));
    }
    for key in map.keys() {
        let mut removed = map.clone();
        removed.remove(key);
        out.push((format!("remove {key}"), Value::Object(removed.clone())));
        let mut beside = map.clone();
        beside.insert(variant(key), map[key].clone());
        out.push((format!("case-variant {key} beside"), Value::Object(beside)));
        removed.insert(variant(key), map[key].clone());
        out.push((format!("rename {key}"), Value::Object(removed)));
    }
    out
}

fn array_mutations(items: &[Value]) -> Vec<(String, Value)> {
    let extra = json!({"name": "extra", "run": "true"});
    let mut out = Vec::new();
    for at in [0, items.len()] {
        let mut inserted = items.to_vec();
        inserted.insert(at, extra.clone());
        out.push((format!("insert step at {at}"), Value::Array(inserted)));
    }
    for at in 0..items.len() {
        let mut removed = items.to_vec();
        removed.remove(at);
        out.push((format!("remove element {at}"), Value::Array(removed)));
        if at + 1 < items.len() {
            let mut swapped = items.to_vec();
            swapped.swap(at, at + 1);
            out.push((format!("swap {at}"), Value::Array(swapped)));
        }
    }
    out
}

fn leaf_mutations(value: &Value) -> Vec<(String, Value)> {
    let mut out = vec![("null".to_owned(), Value::Null), ("empty array".to_owned(), json!([])), ("empty object".to_owned(), json!({}))];
    match value {
        Value::String(text) => {
            for suffix in ["x", "\n", " "] {
                out.push((format!("suffix {suffix:?}"), json!(format!("{text}{suffix}"))));
            }
            out.push(("upper case".to_owned(), json!(text.to_uppercase())));
            out.push(("empty string".to_owned(), json!("")));
        }
        Value::Bool(flag) => out.push(("flip".to_owned(), json!(!flag))),
        Value::Number(_) => out.push(("string".to_owned(), json!("1"))),
        _ => {}
    }
    out
}

fn mutations_at(node: &Value) -> Vec<(String, Value)> {
    match node {
        Value::Object(map) => object_mutations(map),
        Value::Array(items) => array_mutations(items),
        _ => Vec::new(),
    }
    .into_iter()
    .chain(leaf_mutations(node))
    .collect()
}

fn refuse_every_single_change(entry: &Exception, workflow: &mut Value, dir: &Path) -> Result<usize, String> {
    let snapshot = workflow.clone();
    let mut scope: Vec<String> = actual_shape(&snapshot, entry, None)["producers"]
        .as_object()
        .map_or_else(Vec::new, |producers| producers.keys().cloned().collect());
    scope.push(entry.job.to_owned());
    let mut ran = 0;
    for pointer in pointers(&snapshot) {
        let outside = pointer
            .strip_prefix("/jobs/")
            .is_some_and(|rest| !scope.iter().any(|job| rest.split('/').next() == Some(job.as_str())));
        if outside {
            continue;
        }
        let original = workflow.pointer(&pointer).ok_or(pointer.clone())?.clone();
        for (label, replacement) in mutations_at(&original) {
            if replacement == original {
                continue;
            }
            *workflow.pointer_mut(&pointer).ok_or("pointer")? = replacement;
            let accepted = guard(workflow, entry, dir);
            *workflow.pointer_mut(&pointer).ok_or("pointer")? = original.clone();
            assert!(!accepted, "{}: {label} at {pointer} was accepted", entry.workflow);
            ran += 1;
        }
    }
    Ok(ran)
}

fn every_single_field_change_is_refused(workflow_file: &str, job: &str) -> TestResult {
    let entry = publish_entries()
        .find(|entry| entry.workflow == workflow_file && entry.job == job)
        .ok_or("entry")?;
    let (mut workflow, dir) = load(entry)?;
    assert!(guard(&workflow, entry, &dir), "{}: control", entry.workflow);
    let ran = refuse_every_single_change(entry, &mut workflow, &dir)?;
    assert!(ran > 500, "{}: only {ran} mutations ran", entry.workflow);
    assert!(guard(&workflow, entry, &dir), "{}: the workflow was restored", entry.workflow);
    Ok(())
}

macro_rules! every_single_field_change {
    ($name:ident, $workflow:literal, $job:literal) => {
        #[test]
        fn $name() -> TestResult {
            every_single_field_change_is_refused($workflow, $job)
        }
    };
}

every_single_field_change!(any_single_field_change_to_the_ghcr_publish_job_refuses_the_exception, "image-ghcr/image.yml", "image-cluster-svc-publish");
every_single_field_change!(any_single_field_change_to_the_handoff_publish_job_refuses_the_exception, "image-private-handoff/image.yml", "image-cluster-svc-publish");
every_single_field_change!(any_single_field_change_to_the_plain_publish_job_refuses_the_exception, "image-plain/image.yml", "image-plain-svc-publish");
every_single_field_change!(any_single_field_change_to_the_multi_bin_publish_job_refuses_the_exception, "image-workspace/image.yml", "image-multi-bin-svc-publish");
every_single_field_change!(any_single_field_change_to_the_ops_job_publish_job_refuses_the_exception, "image-workspace/image.yml", "image-ops-job-publish");
