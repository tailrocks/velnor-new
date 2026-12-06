// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::release_family::VERSIONS_JOB;
use crate::rules::{
    MISE_ACTION, RenderedJob, RenderedStep, RenderedWorkflow, Rule, RuleViolation, Value,
};

const BUILD_PREFIX: &str = "build-";
const OFF: &[&str] = &[
    "install",
    "cache",
    "env",
    "export_path",
    "add_shims_to_path",
];

fn reads_repository(job: &RenderedJob) -> bool {
    job.id.starts_with(BUILD_PREFIX) || job.id == VERSIONS_JOB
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

fn breaks(step: &RenderedStep) -> bool {
    let action = step
        .uses
        .as_deref()
        .is_some_and(|uses| uses.split('@').next() == Some(MISE_ACTION));
    if action {
        return !isolated_action(step);
    }
    step.run.as_deref().is_some_and(|run| {
        crate::token_commands::rules(run).contains(&Rule::MiseReadsRepositoryConfig)
    })
}

pub(crate) fn violations(workflow: &RenderedWorkflow) -> Vec<RuleViolation> {
    workflow
        .jobs
        .iter()
        .filter(|job| reads_repository(job))
        .flat_map(|job| {
            job.steps
                .iter()
                .enumerate()
                .filter(|(_, step)| breaks(step))
                .map(|(index, _)| RuleViolation {
                    job: job.id.clone(),
                    step: index,
                    rule: Rule::MiseLoadsRepositoryConfigInBuildJob,
                })
        })
        .collect()
}
