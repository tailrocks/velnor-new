// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{MiseBinary, RepoPath, WorkflowPlan, seal};

use crate::events::{concurrency, triggers};
use crate::permission_yaml::permissions;
use crate::routed;
use crate::rules::RenderedWorkflow;
use crate::steps::rendered_job;
use crate::workflow::{ShellcheckMarks, yaml_job};
use crate::yaml::{Yaml, emit, entry, text};
use crate::{
    GENERATED_HEADER, Rule, RuleViolation, env, helper_integrity, render_workflow, verdict_steps,
};

pub(crate) fn document(
    plan: &WorkflowPlan,
    rendered: &RenderedWorkflow,
    roots: &BTreeMap<String, String>,
    marks: ShellcheckMarks,
) -> String {
    let workflow: Vec<_> = [
        Some(entry("name", text(&plan.name))),
        Some(entry("on", triggers(&plan.triggers))),
        Some(entry("permissions", permissions(&plan.permissions))),
        Some(entry("concurrency", concurrency(plan.concurrency))),
        Some(entry("env", env::workflow_env(plan, roots))),
        helper_integrity::defaults(&rendered.jobs).map(|defaults| entry("defaults", defaults)),
        Some(entry(
            "jobs",
            Yaml::Map(
                rendered
                    .jobs
                    .iter()
                    .map(|job| (job.id.clone(), yaml_job(job, marks)))
                    .collect(),
            ),
        )),
    ]
    .into_iter()
    .flatten()
    .collect();
    seal(GENERATED_HEADER, &emit(&workflow))
}

pub fn render(plan: &WorkflowPlan) -> Result<BTreeMap<RepoPath, String>, Vec<RuleViolation>> {
    render_with_mise(plan, None)
}

pub fn render_with_mise(
    plan: &WorkflowPlan,
    mise: Option<&MiseBinary>,
) -> Result<BTreeMap<RepoPath, String>, Vec<RuleViolation>> {
    render_workflow(plan, &rendered_workflow_with_mise(plan, mise)?)
}

pub fn rendered_workflow(plan: &WorkflowPlan) -> Result<RenderedWorkflow, Vec<RuleViolation>> {
    rendered_workflow_with_mise(plan, None)
}

fn rendered_workflow_with_mise(
    plan: &WorkflowPlan,
    mise: Option<&MiseBinary>,
) -> Result<RenderedWorkflow, Vec<RuleViolation>> {
    if let Some(violation) = plan.jobs.iter().find_map(scoped_route_violation) {
        return Err(vec![violation]);
    }
    let budgets = crate::private_handoff::ci::QueueBudgets::for_jobs(&plan.jobs)
        .map_err(|violation| vec![violation])?;
    let mut jobs: Vec<_> = plan
        .jobs
        .iter()
        .map(|job| {
            routed::routed(
                rendered_job(job, plan, mise, &budgets),
                plan.routing.route(job.id.as_str()),
            )
        })
        .collect();
    verdict_steps::fill_reusable(&plan.jobs, &mut jobs);
    Ok(RenderedWorkflow { jobs })
}

fn scoped_route_violation(job: &velnor_model::Job) -> Option<RuleViolation> {
    use velnor_model::{CacheKey, StepKind};

    let scopes: Vec<_> = job
        .steps
        .iter()
        .flat_map(|step| match &step.kind {
            StepKind::CacheRestore(CacheKey::ScopedTools { scope, .. })
            | StepKind::CacheLookup(CacheKey::ScopedTools { scope, .. })
            | StepKind::CacheSave(CacheKey::ScopedTools { scope, .. }) => vec![scope],
            StepKind::ReportCaches {
                caches,
                saved,
                unsuppressed,
                ..
            } => caches
                .iter()
                .chain(saved)
                .chain(unsuppressed)
                .filter_map(|key| match key {
                    CacheKey::ScopedTools { scope, .. } => Some(scope),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        })
        .collect();
    let scope = scopes.first()?;
    let routes: Vec<_> = job
        .steps
        .iter()
        .filter_map(|step| match &step.kind {
            StepKind::ToolsLocal(_, _, route) => Some(route.as_ref()),
            _ => None,
        })
        .collect();
    let valid = !routes.is_empty()
        && scopes.iter().all(|found| *found == *scope)
        && routes
            .iter()
            .all(|route| route.is_some_and(|found| found == *scope));
    (!valid).then(|| RuleViolation {
        job: job.id.to_string(),
        step: 0,
        rule: Rule::StaleScopedToolsRoute,
    })
}
