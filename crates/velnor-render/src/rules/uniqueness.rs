// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_model::REUSE_STEP;

use super::{RenderedWorkflow, Rule, RuleViolation, Value};

pub(super) fn shared_job_names(
    workflow: &RenderedWorkflow,
) -> impl Iterator<Item = RuleViolation> + '_ {
    let reuses = workflow
        .jobs
        .iter()
        .flat_map(|job| &job.steps)
        .any(|step| step.id.as_deref() == Some(REUSE_STEP));
    workflow
        .jobs
        .iter()
        .enumerate()
        .filter(move |(index, job)| {
            let shown = job.name.as_ref().unwrap_or(&job.id);
            reuses
                && workflow.jobs.iter().enumerate().any(|(other, rival)| {
                    other != *index
                        && (rival.name.as_ref().unwrap_or(&rival.id) == shown || rival.id == *shown)
                })
        })
        .map(|(_, job)| RuleViolation {
            job: job.id.clone(),
            step: 0,
            rule: Rule::JobNameShared(job.name.clone().unwrap_or_else(|| job.id.clone())),
        })
}

pub(super) fn duplicate_job_ids(workflow: &RenderedWorkflow) -> Vec<RuleViolation> {
    let mut seen = BTreeSet::new();
    let mut violations = Vec::new();
    for job in &workflow.jobs {
        if !seen.insert(job.id.to_ascii_lowercase()) {
            violations.push(RuleViolation {
                job: job.id.clone(),
                step: 0,
                rule: Rule::DuplicateJobId(job.id.clone()),
            });
        }
    }
    violations
}

pub(super) fn duplicate_artifact_names(workflow: &RenderedWorkflow) -> Vec<RuleViolation> {
    let mut seen = BTreeSet::new();
    let mut violations = Vec::new();
    for job in &workflow.jobs {
        if job.runs_on_axis.is_some() || job.matrix.is_some() {
            continue;
        }
        for (step_index, step) in job.steps.iter().enumerate() {
            if step
                .uses
                .as_deref()
                .is_some_and(|uses| uses.split('@').next() == Some("actions/upload-artifact"))
                && let Some((_, Value::Text(name))) =
                    step.with.iter().find(|(key, _)| key == "name")
                && !seen.insert(name.as_str())
            {
                violations.push(RuleViolation {
                    job: job.id.clone(),
                    step: step_index,
                    rule: Rule::DuplicateArtifactName(name.clone()),
                });
            }
        }
    }
    violations
}
