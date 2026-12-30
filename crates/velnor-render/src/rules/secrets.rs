// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{RenderedJob, RenderedStep, Rule, RuleViolation, Value};
use crate::image_boundary::is_hub_pull_login;
use velnor_model::MisePlatform;

const APP_KEY_ENV: &str = "VELNOR_APP_PRIVATE_KEY";
const REGISTRY_ENV: [&str; 2] = ["VELNOR_HUB_TOKEN", "VELNOR_HUB_USERNAME"];

fn step_texts(step: &RenderedStep) -> impl Iterator<Item = &str> {
    step.env
        .iter()
        .chain(&step.with)
        .map(|(_, value)| match value {
            Value::Text(text) | Value::Expr(text) | Value::BoundedExpr { text, .. } => {
                text.as_str()
            }
            Value::Int(_) | Value::Bool(_) => "",
        })
        .chain(step.run.as_deref())
        .chain(step.condition.as_deref())
}

fn references_app_key(text: &str) -> bool {
    text.to_ascii_lowercase().contains("secrets")
        && text.to_ascii_uppercase().contains("APP_PRIVATE_KEY")
}

fn references_secret(text: &str) -> bool {
    let lowered = text.to_ascii_lowercase();
    lowered.contains("secrets.")
        || lowered.contains("secrets[")
        || lowered.contains("tojson(secrets)")
}

pub(crate) fn reads_any_secret(job: &RenderedJob) -> bool {
    reads_app_key(job)
        || holds_registry_secret(job)
        || job
            .steps
            .iter()
            .any(|step| step_texts(step).any(references_secret))
}

fn carries_app_key(step: &RenderedStep) -> bool {
    step.env.iter().any(|(name, _)| name == APP_KEY_ENV) || step_texts(step).any(references_app_key)
}

fn reads_app_key(job: &RenderedJob) -> bool {
    job.steps.iter().any(carries_app_key)
}

fn holds_registry_secret(job: &RenderedJob) -> bool {
    job.steps.iter().any(|step| {
        step.uses
            .as_deref()
            .is_some_and(|uses| uses.contains("login-action"))
            && !is_hub_pull_login(step)
            || step
                .env
                .iter()
                .any(|(name, _)| REGISTRY_ENV.contains(&name.as_str()))
    })
}

fn writes_environment(step: &RenderedStep) -> bool {
    step.run
        .as_deref()
        .is_some_and(|run| run.contains("GITHUB_ENV") || run.contains("GITHUB_OUTPUT"))
}

pub(super) fn secret_job_violations(
    job: &RenderedJob,
    holds_token: bool,
) -> impl Iterator<Item = RuleViolation> + '_ {
    let reads_key = reads_app_key(job);
    let holds_secret = holds_token || reads_key || holds_registry_secret(job);
    let violation = move |step, rule| RuleViolation {
        job: job.id.clone(),
        step,
        rule,
    };
    let runner = (holds_secret && !MisePlatform::is_linux_x64_pool(&job.runs_on, None))
        .then(|| violation(0, Rule::TokenJobRunnerNotX64(job.runs_on.clone())));
    let legs = job
        .self_hosted_legs
        .iter()
        .filter(move |leg| holds_secret && !MisePlatform::is_linux_x64_pool(leg, None))
        .map(move |leg| violation(0, Rule::TokenJobRunnerNotX64(leg.clone())));
    let trusted = job
        .trusted_runner
        .iter()
        .filter(move |pool| holds_secret && !MisePlatform::is_linux_x64_pool(&pool.label, None))
        .map(move |pool| violation(0, Rule::TokenJobRunnerNotX64(pool.label.clone())));
    let matrix = (holds_secret && (job.matrix.is_some() || job.runs_on_axis.is_some()))
        .then(|| violation(0, Rule::SecretJobMatrix));
    let relays = job
        .steps
        .iter()
        .enumerate()
        .filter(|(_, step)| carries_app_key(step) && writes_environment(step))
        .map(move |(index, _)| violation(index, Rule::AppKeyJobWritesEnvironment));
    runner
        .into_iter()
        .chain(legs)
        .chain(trusted)
        .chain(matrix)
        .chain(relays)
}
