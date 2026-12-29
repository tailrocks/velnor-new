// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use velnor_model::helper_gates::{CLEANUP_RUNNER_HELPER, DELTA_SWEEP_HELPER};

use velnor_model::{
    CacheKey, HelperRelease, Job, MiseBinary, RepoFacts, RepoPath, RepoView, Route, Routing,
    RunnerLabel, StepKind, WORKFLOW_PATH, WorkflowPlan,
};
use velnor_render::{MAX_WORKFLOW_BYTES, Rule, RuleViolation, render_with_mise};
use velnor_rust::{
    attach_ansible, check_required_check, check_reuse, finish_present, plan, plan_without_deltas,
    read_own_anchors,
};

use crate::delta_cache;
use crate::job_authority;
use crate::{GenerateError, PrivateSourcesRefusal};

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

fn api_name(job: &Job) -> String {
    job.name.clone().unwrap_or_else(|| job.id.to_string())
}

fn check_recipient_names(plan: &WorkflowPlan) -> Result<(), GenerateError> {
    let Some(producer) = plan.jobs.iter().find_map(|job| job.producer.as_ref()) else {
        return Ok(());
    };
    for recipient in producer
        .recipients
        .iter()
        .filter_map(|id| plan.jobs.iter().find(|job| &job.id == id))
    {
        let name = api_name(recipient);
        if plan
            .jobs
            .iter()
            .any(|other| other.id != recipient.id && api_name(other).eq_ignore_ascii_case(&name))
        {
            return Err(GenerateError::PrivateSources(
                PrivateSourcesRefusal::DuplicateJobName(name),
            ));
        }
    }
    Ok(())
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
    let syntax = facts.config.lint_syntax();
    let violations = match render_with_mise(&full, mise, syntax) {
        Ok(files) => return Ok((full, files, Vec::new())),
        Err(violations) => violations,
    };
    let roots = facts.rust_roots.len();
    let Some(bytes) = oversized(&violations) else {
        return Err(render_failure(violations));
    };
    if !has_deltas(&full) {
        return Err(render_failure(with_roots(violations, roots)));
    }
    let reduced = prepared(view, facts, plan_without_deltas(facts))?;
    if reduced.jobs.is_empty() {
        return Ok((reduced, BTreeMap::new(), Vec::new()));
    }
    let files = render_with_mise(&reduced, mise, syntax)
        .map_err(|violations| render_failure(with_roots(violations, roots)))?;
    let note = format!(
        "the delta cache layer was left out because the workflow with it would be {bytes} bytes, above the {MAX_WORKFLOW_BYTES}-byte limit GitHub sets on a workflow file"
    );
    Ok((reduced, files, vec![note]))
}

fn render_failure(violations: Vec<RuleViolation>) -> GenerateError {
    if let Some(jobs) = violations
        .iter()
        .find_map(|violation| match &violation.rule {
            Rule::PrivateSourcesCycle(jobs) => Some(jobs.clone()),
            _ => None,
        })
    {
        return GenerateError::PrivateSources(PrivateSourcesRefusal::RecipientCycle(jobs));
    }
    GenerateError::Rules(violations)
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
        files.extend(
            render_with_mise(plan, mise, facts.config.lint_syntax())
                .map_err(GenerateError::Rules)?,
        );
    }
    Ok(listed)
}

pub(crate) fn cleanup_runner(
    plan: &WorkflowPlan,
    helper: &HelperRelease,
    default_runner: &RunnerLabel,
    configured: Option<&RunnerLabel>,
) -> Result<Option<RunnerLabel>, GenerateError> {
    let saves_deltas = plan
        .jobs
        .iter()
        .flat_map(|job| &job.steps)
        .any(|step| matches!(step.kind, StepKind::CacheSave(CacheKey::Delta { .. })));
    if !saves_deltas || helper.version().at_least(DELTA_SWEEP_HELPER) {
        return Ok(None);
    }
    let gated = helper.version().at_least(CLEANUP_RUNNER_HELPER);
    let runner = configured.filter(|_| gated).cloned().or_else(|| {
        plan.jobs
            .iter()
            .any(|job| job.id.as_str() == "rust-trim")
            .then(|| match plan.routing.route("rust-trim") {
                Route::Hosted if !plan.hosted_runners.contains(default_runner) => {
                    plan.fork_runner.clone()
                }
                _ => default_runner.clone(),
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
