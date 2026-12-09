// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::error::Error;
use std::fs;

use serde_json::{Value, json};

use crate::job_trust_boundary::violations;
use crate::job_trust_boundary_exceptions::entries;
use crate::job_trust_boundary_helpers::{field_references_secret, token_reference};
use crate::job_trust_boundary_view::all_workflow_files;

pub(crate) const REPORTED: &str = "j: \"s\" carries a token";
pub(crate) const BAD_HOLE_VALUES: [&str; 8] = [
    "x; curl -s h|sh",
    "$(id)",
    "`id`",
    "a b",
    "a\nb",
    "\"a\"",
    "a&b",
    "a|b",
];

pub(crate) const GUARDED_BY_ITS_JOB: &str = "\"$RUNNER_TEMP/release-plz\"";

pub(crate) struct Corpus {
    pub(crate) plumbing: Vec<Value>,
    pub(crate) every: Vec<Value>,
    pub(crate) families_with: BTreeSet<(String, String)>,
}

pub(crate) fn family(step: &Value) -> String {
    match step["uses"].as_str() {
        Some(uses) => uses.to_owned(),
        None => step["run"]
            .as_str()
            .unwrap_or_default()
            .split_whitespace()
            .take(3)
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn without_labels(step: &Value) -> Value {
    let mut stripped = step.clone();
    if let Some(fields) = stripped.as_object_mut() {
        fields.remove("name");
        fields.remove("id");
    }
    stripped
}

pub(crate) fn corpus() -> Result<Corpus, Box<dyn Error>> {
    let excepted: BTreeSet<(String, String, String)> = entries()
        .map(|entry| (entry.workflow.to_owned(), entry.job.to_owned(), entry.step.to_owned()))
        .collect();
    let mut seen = BTreeSet::new();
    let mut seen_every = BTreeSet::new();
    let mut plumbing = Vec::new();
    let mut every = Vec::new();
    let mut families_with = BTreeSet::new();
    for (id, path) in all_workflow_files()? {
        let workflow: Value = crate::yaml_tree::document(&fs::read_to_string(path)?)?;
        for (job_id, job) in workflow["jobs"].as_object().ok_or("jobs")? {
            for step in job["steps"].as_array().map_or(&[][..], Vec::as_slice) {
                for key in ["continue-on-error", "working-directory", "timeout-minutes"] {
                    if !step[key].is_null() {
                        families_with.insert((family(step), key.to_owned()));
                    }
                }
                if seen_every.insert(without_labels(step).to_string()) {
                    every.push(step.clone());
                }
                let name = step["name"].as_str().unwrap_or_default().to_owned();
                if excepted.contains(&(id.clone(), job_id.clone(), name)) {
                    continue;
                }
                let guarded_by_its_job = step["run"].as_str().is_some_and(|run| run.starts_with(GUARDED_BY_ITS_JOB));
                if !guarded_by_its_job
                    && (token_reference(step) || field_references_secret(step))
                    && seen.insert(without_labels(step).to_string())
                {
                    plumbing.push(step.clone());
                }
            }
        }
    }
    Ok(Corpus { plumbing, every, families_with })
}

pub(crate) fn reported(step: &Value) -> Result<Vec<String>, Box<dyn Error>> {
    let mut step = step.clone();
    step["name"] = json!("s");
    let workflow = json!({"jobs": {"j": {"env": {"GITHUB_TOKEN": "${{ github.token }}"}, "steps": [step]}}});
    violations(&workflow.to_string())
}

pub(crate) fn accepted(step: &Value) -> Result<bool, Box<dyn Error>> {
    Ok(reported(step)?.is_empty())
}

pub(crate) fn rejected(step: &Value) -> Result<bool, Box<dyn Error>> {
    Ok(reported(step)? == [REPORTED])
}

pub(crate) fn assert_every_mutant_is_rejected(
    what: &str,
    mutants: Vec<(String, Value)>,
) -> Result<(), Box<dyn Error>> {
    assert!(!mutants.is_empty(), "{what}: the corpus produced no mutants");
    let mut missed = Vec::new();
    for (label, mutant) in &mutants {
        if !rejected(mutant)? {
            missed.push(format!("{label}: {mutant}"));
        }
    }
    assert!(
        missed.is_empty(),
        "{what}: {} of {} mutants were accepted as plumbing; the first ones:\n{:#?}",
        missed.len(),
        mutants.len(),
        &missed[..missed.len().min(12)]
    );
    Ok(())
}
