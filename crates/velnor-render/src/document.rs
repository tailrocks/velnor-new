// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{LintSyntax, MiseBinary, RepoPath, StepKind, WORKFLOW_PATH, WorkflowPlan, seal};

use crate::events::{concurrency, triggers};
use crate::permission_yaml::permissions;
use crate::routed;
use crate::rules::{MAX_WORKFLOW_BYTES, RenderedWorkflow, Rule, check_rules_with_env};
use crate::steps::rendered_job;
use crate::workflow::{ShellcheckMarks, yaml_job};
use crate::yaml::{Yaml, emit, entry, text};
use crate::{
    GENERATED_HEADER, RuleViolation, env, helper_integrity, rule_messages, source_roots,
    verdict_steps,
};

pub(crate) fn document(
    plan: &WorkflowPlan,
    rendered: &RenderedWorkflow,
    roots: &BTreeMap<String, String>,
    marks: ShellcheckMarks,
    syntax: LintSyntax,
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
                    .map(|job| (job.id.clone(), yaml_job(job, marks, syntax)))
                    .collect(),
            ),
        )),
    ]
    .into_iter()
    .flatten()
    .collect();
    seal(GENERATED_HEADER, &emit(&workflow, syntax))
}

pub fn render_workflow(
    plan: &WorkflowPlan,
    rendered: &RenderedWorkflow,
    syntax: LintSyntax,
) -> Result<BTreeMap<RepoPath, String>, Vec<RuleViolation>> {
    check_rules_with_env(rendered, &plan.bun_env)?;
    crate::rules::check_id_token_jobs(rendered)?;
    let roots = source_roots::workflow_roots(plan)?;
    let mut file = document(plan, rendered, &roots, ShellcheckMarks::Steps, syntax);
    if file.len() > MAX_WORKFLOW_BYTES {
        file = document(plan, rendered, &roots, ShellcheckMarks::Jobs, syntax);
    }
    if file.len() > MAX_WORKFLOW_BYTES {
        return Err(vec![rule_messages::size_report::too_large(
            WORKFLOW_PATH.as_str(),
            &file,
        )]);
    }
    Ok(BTreeMap::from([(WORKFLOW_PATH, file)]))
}

pub fn render(
    plan: &WorkflowPlan,
    syntax: LintSyntax,
) -> Result<BTreeMap<RepoPath, String>, Vec<RuleViolation>> {
    render_with_mise(plan, None, syntax)
}

pub fn render_with_mise(
    plan: &WorkflowPlan,
    mise: Option<&MiseBinary>,
    syntax: LintSyntax,
) -> Result<BTreeMap<RepoPath, String>, Vec<RuleViolation>> {
    render_workflow(plan, &rendered_workflow_with_mise(plan, mise)?, syntax)
}

pub fn trusted_workflow_steps(
    plan: &WorkflowPlan,
    mise: Option<&MiseBinary>,
    syntax: LintSyntax,
) -> Result<String, Vec<RuleViolation>> {
    rendered_workflow_with_mise(plan, mise)
        .map(|rendered| crate::token_trust::trusted_steps(&rendered, syntax))
}

pub fn rendered_workflow(plan: &WorkflowPlan) -> Result<RenderedWorkflow, Vec<RuleViolation>> {
    rendered_workflow_with_mise(plan, None)
}

fn rendered_workflow_with_mise(
    plan: &WorkflowPlan,
    mise: Option<&MiseBinary>,
) -> Result<RenderedWorkflow, Vec<RuleViolation>> {
    let invalid_downloads: Vec<_> = plan
        .jobs
        .iter()
        .flat_map(|job| {
            job.steps
                .iter()
                .enumerate()
                .filter_map(move |(index, step)| {
                    let StepKind::DownloadInputsReads { directory, .. } = &step.kind else {
                        return None;
                    };
                    let paired = job.steps.iter().any(|candidate| {
                        matches!(
                            &candidate.kind,
                            StepKind::InputsAuditRootWithLintReads {
                                directory: audit_root,
                                ..
                            } if audit_root == directory
                        )
                    });
                    (!paired).then(|| RuleViolation {
                        job: job.id.to_string(),
                        step: index,
                        rule: Rule::LintReadsDownloadWithoutAudit,
                    })
                })
        })
        .collect();
    if !invalid_downloads.is_empty() {
        return Err(invalid_downloads);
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
