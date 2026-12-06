// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::release_tools::{INSTALL, ISOLATION_ENV};
use crate::rules::{
    MISE_ACTION, RenderedJob, RenderedStep, RenderedWorkflow, Rule, RuleViolation, Value,
    holds_app_token,
};

const CHECKOUT_ACTION: &str = "actions/checkout";
const OFF: &[&str] = &[
    "install",
    "cache",
    "env",
    "export_path",
    "add_shims_to_path",
];

fn uses(step: &RenderedStep, action: &str) -> bool {
    step.uses
        .as_deref()
        .is_some_and(|used| used.split('@').next() == Some(action))
}

fn works_on_repository_code(job: &RenderedJob) -> bool {
    job.steps.iter().any(|step| uses(step, CHECKOUT_ACTION)) || holds_app_token(job)
}

fn input<'a>(step: &'a RenderedStep, name: &str) -> Option<&'a Value> {
    step.with
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

fn isolated_action(step: &RenderedStep) -> bool {
    OFF.iter()
        .all(|name| input(step, name) == Some(&Value::Bool(false)))
        && input(step, "working_directory") == Some(&Value::Expr("${{ runner.temp }}".to_owned()))
        && input(step, "install_args").is_none()
}

fn runs_mise(step: &RenderedStep) -> bool {
    step.run.as_deref().is_some_and(|run| {
        run == INSTALL
            || crate::token_commands::rules(run).contains(&Rule::MiseReadsRepositoryConfig)
    })
}

fn breaks(step: &RenderedStep) -> bool {
    if uses(step, MISE_ACTION) {
        return !isolated_action(step);
    }
    step.run.as_deref().is_some_and(|run| {
        run != INSTALL
            && crate::token_commands::rules(run).contains(&Rule::MiseReadsRepositoryConfig)
    })
}

fn names_mise(step: &RenderedStep) -> bool {
    uses(step, MISE_ACTION) || runs_mise(step)
}

fn sets_isolation(job: &RenderedJob) -> bool {
    ISOLATION_ENV.iter().all(|name| {
        job.env
            .iter()
            .any(|(key, value)| key == name && *value == Value::Text("1".to_owned()))
    })
}

fn violation(job: &RenderedJob, step: usize) -> RuleViolation {
    RuleViolation {
        job: job.id.clone(),
        step,
        rule: Rule::MiseLoadsRepositoryConfigInBuildJob,
    }
}

pub(crate) fn violations(workflow: &RenderedWorkflow) -> Vec<RuleViolation> {
    workflow
        .jobs
        .iter()
        .filter(|job| works_on_repository_code(job) && job.steps.iter().any(names_mise))
        .flat_map(|job| {
            let missing = (!sets_isolation(job)).then(|| violation(job, 0));
            let broken = job
                .steps
                .iter()
                .enumerate()
                .filter(|(_, step)| breaks(step))
                .map(|(index, _)| violation(job, index));
            missing.into_iter().chain(broken)
        })
        .collect()
}
