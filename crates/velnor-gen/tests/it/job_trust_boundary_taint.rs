// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! Taint by the job graph. An output bears a credential when its expression reaches one: a secret or a token, the
//! output of a step that mints a credential, or of a step that runs repository code in a job that holds one, or the
//! bearing output of another job. A job that runs repository code must not read a bearing output, whatever the
//! output is called and wherever the read is (job `env`, step `env`, `with`, `if`, `run`, `services`, `container`).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::job_trust_boundary_credential::{holds_a_write_permission, references_a_secret, references_a_token};
use crate::job_trust_boundary_helpers::{calls_repository_workflow, runs_repository_code, token_reference, value_references_secret};
use crate::job_trust_boundary_location::current_directory;
use crate::job_trust_boundary_refs::{JOBS, NEEDS, Read, STEPS, reads_of};

/// Any output of the job, for a job whose outputs are not declared here (a call of a reusable workflow).
const EVERY_OUTPUT: &str = "*";

/// How many levels of reusable workflow are read; a deeper call counts as bearing every output.
const CALL_DEPTH: usize = 3;

type Bearing = BTreeMap<String, BTreeSet<String>>;

fn lower(id: &str) -> String {
    id.to_ascii_lowercase()
}

fn direct_needs(job: &Value) -> Vec<String> {
    match &job["needs"] {
        Value::String(one) => vec![lower(one)],
        Value::Array(many) => many.iter().filter_map(|need| need.as_str().map(lower)).collect(),
        _ => Vec::new(),
    }
}

/// The step that creates a credential: the helper that mints an App token. Every other step that is not
/// repository code is a known generated step, which publishes nothing secret.
fn mints_a_credential(step: &Value) -> bool {
    step["run"].as_str().is_some_and(|run| run.contains("app-token"))
}

fn bearing_output(bearing: &Bearing, job: &str, output: Option<&str>) -> bool {
    bearing.get(job).is_some_and(|outputs| {
        outputs.contains(EVERY_OUTPUT) || output.map_or(!outputs.is_empty(), |name| outputs.contains(name))
    })
}

fn tainted_by(reads: Vec<Read>, direct: &[String], bearing: &Bearing) -> BTreeSet<String> {
    let mut tainted = BTreeSet::new();
    for Read { id, output } in reads {
        match id {
            Some(id) if bearing_output(bearing, &id, output.as_deref()) => {
                tainted.insert(id);
            }
            None => tainted.extend(direct.iter().filter(|need| bearing_output(bearing, need, output.as_deref())).cloned()),
            Some(_) => {}
        }
    }
    tainted
}

/// The jobs that `job` reads a bearing output of.
pub(crate) fn tainted_reads(job: &Value, bearing: &Bearing) -> BTreeSet<String> {
    tainted_by(reads_of(job, NEEDS.0, NEEDS.1), &direct_needs(job), bearing)
}

fn bearing_steps(job: &Value, holding: bool) -> BTreeSet<String> {
    job["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| mints_a_credential(step) || (holding && runs_repository_code(step)))
        .filter_map(|step| step["id"].as_str().map(lower))
        .collect()
}

/// Whether the expression of a job output reaches a credential.
fn expression_bears(expression: &Value, steps: &BTreeSet<String>, bearing: &Bearing, direct: &[String]) -> bool {
    value_references_secret(expression)
        || token_reference(expression)
        || reads_of(expression, STEPS.0, STEPS.1).iter().any(|Read { id, .. }| id.as_ref().map_or(!steps.is_empty(), |id| steps.contains(id)))
        || !tainted_by(reads_of(expression, NEEDS.0, NEEDS.1), direct, bearing).is_empty()
}

/// The bearing outputs of a local reusable workflow, by the name its caller reads them under: those of
/// `on.workflow_call.outputs` whose value reaches a credential. `None` when the file cannot be read.
fn callee_outputs(uses: &str, depth: usize) -> Option<BTreeSet<String>> {
    let file = uses.strip_prefix("./.github/workflows/")?;
    let single = matches!(std::path::Path::new(file).components().collect::<Vec<_>>().as_slice(), [std::path::Component::Normal(_)]);
    if !single || depth == 0 {
        return None;
    }
    let callee = crate::yaml_tree::document(&std::fs::read_to_string(current_directory()?.join(file)).ok()?).ok()?;
    let bearing = bearing_outputs_at(&callee, depth - 1);
    let declared = callee["on"]["workflow_call"]["outputs"].as_object()?;
    Some(
        declared
            .iter()
            .filter(|(_, output)| {
                let value = &output["value"];
                value_references_secret(value)
                    || token_reference(value)
                    || reads_of(value, JOBS.0, JOBS.1).iter().any(|Read { id, output }| match id {
                        Some(id) => bearing_output(&bearing, id, output.as_deref()),
                        None => bearing.keys().any(|job| bearing_output(&bearing, job, output.as_deref())),
                    })
            })
            .map(|(name, _)| lower(name))
            .collect(),
    )
}

/// The outputs of a workflow that bear a credential, by lowercase job id: the least fixed point of the rules above.
pub(crate) fn bearing_outputs(workflow: &Value) -> Bearing {
    bearing_outputs_at(workflow, CALL_DEPTH)
}

fn bearing_outputs_at(workflow: &Value, depth: usize) -> Bearing {
    let jobs: Vec<(String, &Value)> = workflow["jobs"].as_object().into_iter().flatten().map(|(id, job)| (lower(id), job)).collect();
    let mut bearing = Bearing::new();
    loop {
        let mut next = Bearing::new();
        for (id, job) in &jobs {
            if job["outputs"].is_null() && !calls_repository_workflow(job) {
                continue;
            }
            let holding = references_a_secret(job, workflow) || references_a_token(job, workflow) || holds_a_write_permission(job, workflow) || !tainted_reads(job, &bearing).is_empty();
            let steps = bearing_steps(job, holding);
            let direct = direct_needs(job);
            let mut outputs: BTreeSet<String> = job["outputs"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, expression)| expression_bears(expression, &steps, &bearing, &direct))
                .map(|(name, _)| lower(name))
                .collect();
            if holding && calls_repository_workflow(job) {
                outputs.extend(job["uses"].as_str().and_then(|uses| callee_outputs(uses, depth)).unwrap_or_else(|| BTreeSet::from([EVERY_OUTPUT.to_owned()])));
            }
            if !outputs.is_empty() {
                next.insert(id.clone(), outputs);
            }
        }
        if next == bearing {
            return bearing;
        }
        bearing = next;
    }
}

fn step_ids(job: &Value) -> BTreeSet<String> {
    job["steps"].as_array().into_iter().flatten().filter_map(|step| step["id"].as_str().map(lower)).collect()
}

/// The steps of one job that mint a credential, and every step id the job has.
pub(crate) struct Minted {
    minting: BTreeSet<String>,
    known: BTreeSet<String>,
}

impl Minted {
    pub(crate) fn of(job: &Value) -> Self {
        Self { minting: bearing_steps(job, false), known: step_ids(job) }
    }

    /// Whether a step reads an output of a step of its own job that mints a credential. A step that runs code in
    /// the job is not one: it already shares the job's credentials with the reader, and only the job's outputs
    /// carry them elsewhere. A read of a step the job does not have cannot be resolved and counts as minting.
    pub(crate) fn read_by(&self, step: &Value) -> bool {
        let reviewed_report = is_the_reviewed_report(step);
        let reads = if reviewed_report { reads_of(&without_the_report_context(step), STEPS.0, STEPS.1) } else { reads_of(step, STEPS.0, STEPS.1) };
        reads.iter().any(|Read { id, .. }| match id {
            Some(id) => self.minting.contains(id) || !self.known.contains(id),
            None => !self.minting.is_empty(),
        })
    }
}

/// The generated report step (`. "$VELNOR_EXEC" report`) is given the whole steps context to read the cache
/// outcomes of the job (`crates/velnor-ci/src/io/report.rs`, `observe_caches`), and `envs.txt` reviews that one value.
/// It is not a read of a minted credential; the same value in any other step is.
fn is_the_reviewed_report(step: &Value) -> bool {
    step["run"].as_str() == Some(". \"$VELNOR_EXEC\" report")
        && step["uses"].is_null()
        && step["env"]["VELNOR_REPORT_STEPS"].as_str().is_some_and(|value| value == "${{ toJSON(steps) }}")
}

fn without_the_report_context(step: &Value) -> Value {
    let mut step = step.clone();
    if let Some(env) = step["env"].as_object_mut() {
        env.remove("VELNOR_REPORT_STEPS");
    }
    step
}
