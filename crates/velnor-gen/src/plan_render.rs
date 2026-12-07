// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{
    CacheKey, HelperRelease, RepoFacts, RepoPath, RepoView, Route, Routing, RunnerLabel, StepKind,
    WORKFLOW_PATH, WorkflowPlan,
};
use velnor_render::{MAX_WORKFLOW_BYTES, MiseBinary, Rule, RuleViolation, render_with_mise};
use velnor_rust::{
    attach_ansible, check_required_check, check_reuse, finish_present, plan, plan_without_deltas,
    read_own_anchors,
};

use crate::GenerateError;
use crate::delta_cache;
use crate::job_authority;

pub(crate) type RenderedPlan = (WorkflowPlan, BTreeMap<RepoPath, String>, Vec<String>);

fn prepared(
    view: &RepoView,
    facts: &RepoFacts,
    mut plan: WorkflowPlan,
) -> Result<WorkflowPlan, GenerateError> {
    attach_ansible(view, facts, &mut plan).map_err(GenerateError::Detect)?;
    if facts.rust_roots.is_empty() {
        finish_present(facts, &mut plan.jobs);
    }
    delta_cache::validate_staging(view, &plan)?;
    check_required_check(facts, &plan)?;
    check_reuse(facts, &plan).map_err(GenerateError::Detect)?;
    check_recipient_names(&plan)?;
    Ok(plan)
}

fn check_recipient_names(plan: &WorkflowPlan) -> Result<(), GenerateError> {
    let Some(producer) = plan.jobs.iter().find_map(|job| job.producer.as_ref()) else {
        return Ok(());
    };
    let names = producer
        .recipients
        .iter()
        .filter_map(|id| plan.jobs.iter().find(|job| &job.id == id))
        .map(|job| job.name.clone().unwrap_or_else(|| job.id.to_string()));
    match first_duplicate(names) {
        Some(name) => Err(GenerateError::DuplicateCompilingJobName(name)),
        None => Ok(()),
    }
}

fn first_duplicate(names: impl Iterator<Item = String>) -> Option<String> {
    let mut seen: Vec<String> = Vec::new();
    for name in names {
        let folded = name.to_lowercase();
        if seen.contains(&folded) {
            return Some(name);
        }
        seen.push(folded);
    }
    None
}

pub(crate) fn plan_and_render(
    view: &RepoView,
    facts: &RepoFacts,
    mise: Option<&MiseBinary>,
) -> Result<RenderedPlan, GenerateError> {
    let full = prepared(view, facts, plan(facts))?;
    if full.jobs.is_empty() {
        return Ok((full, BTreeMap::new(), Vec::new()));
    }
    let violations = match render_with_mise(&full, mise) {
        Ok(files) => return Ok((full, files, Vec::new())),
        Err(violations) => violations,
    };
    let roots = facts.rust_roots.len();
    let Some(bytes) = oversized(&violations) else {
        return Err(GenerateError::Rules(violations));
    };
    if !has_deltas(&full) {
        return Err(GenerateError::Rules(with_roots(violations, roots)));
    }
    let reduced = prepared(view, facts, plan_without_deltas(facts))?;
    if reduced.jobs.is_empty() {
        return Ok((reduced, BTreeMap::new(), Vec::new()));
    }
    let files = render_with_mise(&reduced, mise)
        .map_err(|violations| GenerateError::Rules(with_roots(violations, roots)))?;
    let note = format!(
        "the delta cache layer was left out because the workflow with it would be {bytes} bytes, above the {MAX_WORKFLOW_BYTES}-byte limit GitHub sets on a workflow file"
    );
    Ok((reduced, files, vec![note]))
}

fn with_roots(mut violations: Vec<RuleViolation>, roots: usize) -> Vec<RuleViolation> {
    for violation in &mut violations {
        if matches!(violation.rule, Rule::WorkflowTooLarge(_)) {
            violation.job = format!("{}; {roots} Cargo roots", violation.job);
        }
    }
    violations
}

fn oversized(violations: &[RuleViolation]) -> Option<usize> {
    let mut bytes = None;
    for violation in violations {
        let Rule::WorkflowTooLarge(size) = &violation.rule else {
            return None;
        };
        bytes = Some(*size);
    }
    bytes
}

fn has_deltas(plan: &WorkflowPlan) -> bool {
    plan.jobs.iter().flat_map(|job| &job.steps).any(|step| {
        matches!(
            step.kind,
            StepKind::CacheRestore(CacheKey::Delta { .. })
                | StepKind::CacheSave(CacheKey::Delta { .. })
        )
    })
}

pub(crate) fn routed(
    view: &RepoView,
    facts: &RepoFacts,
    plan: &mut WorkflowPlan,
    files: &mut BTreeMap<RepoPath, String>,
    mise: Option<&MiseBinary>,
) -> Result<Vec<RepoPath>, GenerateError> {
    let listed =
        job_authority::routed_workflows(view, facts).map_err(GenerateError::JobAuthority)?;
    let Some(text) = files.get(&WORKFLOW_PATH) else {
        return Ok(listed);
    };
    let routing = job_authority::routing(&listed, &WORKFLOW_PATH, text);
    if routing != Routing::Unchanged {
        read_own_anchors(facts, &mut plan.jobs, |job| routing.route(job.as_str()));
        plan.routing = routing;
        files.extend(render_with_mise(plan, mise).map_err(GenerateError::Rules)?);
    }
    Ok(listed)
}

pub(crate) fn cleanup_runner(
    plan: &WorkflowPlan,
    helper: &HelperRelease,
    configured: Option<&RunnerLabel>,
) -> Result<Option<RunnerLabel>, GenerateError> {
    let saves_deltas = plan
        .jobs
        .iter()
        .flat_map(|job| &job.steps)
        .any(|step| matches!(step.kind, StepKind::CacheSave(CacheKey::Delta { .. })));
    if !saves_deltas {
        return Ok(None);
    }
    let gated = helper.version().at_least(crate::CLEANUP_RUNNER_HELPER);
    let runner = configured.filter(|_| gated).cloned().or_else(|| {
        plan.jobs
            .iter()
            .find(|job| job.id.as_str() == "rust-trim")
            .map(|job| match plan.routing.route(job.id.as_str()) {
                Route::Hosted if !plan.hosted_runners.contains(&job.runs_on) => {
                    plan.fork_runner.clone()
                }
                _ => job.runs_on.clone(),
            })
    });
    match runner {
        Some(runner) if gated && never_admits_workflow_run(&runner) => {
            Err(GenerateError::CleanupRunnerNeverAdmitsWorkflowRun {
                runner: runner.as_str().to_owned(),
            })
        }
        other => Ok(other),
    }
}

fn never_admits_workflow_run(runner: &RunnerLabel) -> bool {
    let label = runner.as_str().to_ascii_lowercase();
    label == "velnor-mac" || label.starts_with("velnor-mac-")
}

#[cfg(test)]
mod tests {
    use super::first_duplicate;

    #[test]
    fn two_jobs_whose_names_can_be_equal_are_found_without_regard_to_case() {
        let names = |list: &[&str]| {
            list.iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            first_duplicate(names(&["Rust test", "Lint", "rust TEST"]).into_iter()),
            Some("rust TEST".to_owned())
        );
        assert_eq!(
            first_duplicate(names(&["Rust test", "Lint"]).into_iter()),
            None
        );
    }
}
