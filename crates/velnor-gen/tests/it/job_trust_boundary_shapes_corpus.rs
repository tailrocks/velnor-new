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

pub(crate) use crate::job_trust_boundary_shapes::family;

pub(crate) const ISOLATED_JOB: &str = "family";
pub(crate) const REPORTED: &str = "family: \"s\" carries a token";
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

const WORKERS: usize = 4;

pub(crate) const GUARDED_BY_ITS_JOB: &str = "\"$RUNNER_TEMP/release-plz\"";

pub(crate) struct Corpus {
    pub(crate) plumbing: Vec<Value>,
    pub(crate) every: Vec<Value>,
    pub(crate) families_with: BTreeSet<(String, String)>,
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
    let excepted: BTreeSet<(String, String)> = entries()
        .map(|entry| (entry.workflow.to_owned(), entry.job.to_owned()))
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
                if excepted.contains(&(id.clone(), job_id.clone())) && !accepted(step)? {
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
    let workflow = json!({"jobs": {ISOLATED_JOB: {"env": {"GITHUB_TOKEN": "${{ github.token }}"}, "steps": [step]}}});
    crate::job_trust_boundary_location::in_workflow("release-bin/release.yml", || violations(&workflow.to_string()))
}

pub(crate) fn accepted(step: &Value) -> Result<bool, Box<dyn Error>> {
    Ok(reported(step)?.is_empty())
}

pub(crate) fn rejected(step: &Value) -> Result<bool, Box<dyn Error>> {
    Ok(reported(step)? == [REPORTED])
}

fn missed_in(mutants: &[(String, Value)]) -> Result<Vec<String>, String> {
    let mut missed = Vec::new();
    for (label, mutant) in mutants {
        if !rejected(mutant).map_err(|error| format!("{label}: {error}"))? {
            missed.push(format!("{label}: {mutant}"));
        }
    }
    Ok(missed)
}

pub(crate) fn assert_every_mutant_is_rejected(
    what: &str,
    mutants: &[(String, Value)],
) -> Result<(), Box<dyn Error>> {
    assert!(!mutants.is_empty(), "{what}: the corpus produced no mutants");
    let missed = std::thread::scope(|scope| {
        let workers: Vec<_> = mutants
            .chunks(mutants.len().div_ceil(WORKERS))
            .map(|mine| scope.spawn(move || missed_in(mine)))
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap_or_else(|_| Err("a worker panicked".to_owned())))
            .collect::<Result<Vec<_>, _>>()
    })?
    .concat();
    assert!(
        missed.is_empty(),
        "{what}: {} of {} mutants were accepted as plumbing; the first ones:\n{:#?}",
        missed.len(),
        mutants.len(),
        &missed[..missed.len().min(12)]
    );
    Ok(())
}
