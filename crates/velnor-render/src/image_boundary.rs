// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::rules::{RenderedJob, RenderedStep, Rule, RuleViolation, Value};

const SECRET_NAMES: &[&str] = &["TOKEN", "PASSWORD", "SECRET", "CREDENTIAL", "AUTH", "KEY"];
const SECRET_EXPRESSIONS: &[&str] = &["secrets.", "github.token", "vars.", "app-token"];
const CODE_JOB_SCOPES: &[(&str, &str)] = &[
    ("actions", "read"),
    ("contents", "read"),
    ("pull-requests", "read"),
];

fn runs_repository_code(step: &RenderedStep) -> bool {
    step.run
        .as_deref()
        .is_some_and(|run| run.contains("cargo") || run.contains("$VELNOR_EXEC\" run "))
        || step
            .uses
            .as_deref()
            .is_some_and(|uses| uses.starts_with("./"))
}

fn action_name(step: &RenderedStep) -> Option<&str> {
    step.uses
        .as_deref()
        .map(|uses| uses.split('@').next().unwrap_or(uses).trim_end_matches('/'))
}

fn is_action(step: &RenderedStep, expected: &str) -> bool {
    action_name(step).is_some_and(|name| name.eq_ignore_ascii_case(expected))
}

fn runs_oci_repository_code(step: &RenderedStep) -> bool {
    runs_repository_code(step) || is_action(step, "docker/build-push-action")
}

fn text(value: &Value) -> &str {
    match value {
        Value::Text(text) | Value::Expr(text) | Value::BoundedExpr { text, .. } => text,
        Value::Int(_) | Value::Bool(_) => "",
    }
}

fn has_secret_expression(entries: &[(String, Value)], allow_github_token: bool) -> bool {
    entries.iter().any(|(_, value)| {
        let raw = text(value);
        SECRET_EXPRESSIONS
            .iter()
            .filter(|marker| !(allow_github_token && **marker == "github.token"))
            .any(|marker| raw.contains(marker))
    })
}

fn carries_named_secret(entries: &[(String, Value)], allow_github_token: bool) -> bool {
    entries.iter().any(|(name, value)| {
        let upper = name.to_ascii_uppercase();
        let raw = text(value);
        let secret_expr = SECRET_EXPRESSIONS
            .iter()
            .filter(|marker| !(allow_github_token && **marker == "github.token"))
            .any(|marker| raw.contains(marker));
        if allow_github_token && upper == "GITHUB_TOKEN" && !raw.contains("secrets.") {
            return secret_expr;
        }
        SECRET_NAMES.iter().any(|marker| upper.contains(marker)) || secret_expr
    })
}

fn carries_action_login(step: &RenderedStep) -> bool {
    step.uses.as_deref().is_some_and(|uses| {
        uses.contains("login-action") || uses.contains("create-github-app-token")
    })
}

fn carries_a_secret(step: &RenderedStep) -> bool {
    carries_named_secret(&step.env, false)
        || carries_named_secret(&step.with, false)
        || carries_action_login(step)
}

fn carries_early_oci_secret(step: &RenderedStep, allow_github_token: bool) -> bool {
    carries_named_secret(&step.env, allow_github_token)
        || has_secret_expression(&step.with, allow_github_token)
        || carries_action_login(step)
}

fn violation(job: &RenderedJob, step: usize, why: &'static str) -> RuleViolation {
    RuleViolation {
        job: job.id.clone(),
        step,
        rule: Rule::ImageBoundary(why),
    }
}

#[must_use]
pub fn check_image_boundary(jobs: &[RenderedJob]) -> Vec<RuleViolation> {
    check_boundary(jobs, false)
}

#[must_use]
pub fn check_oci_image_boundary(jobs: &[RenderedJob]) -> Vec<RuleViolation> {
    check_boundary(jobs, true)
}

fn check_boundary(jobs: &[RenderedJob], oci: bool) -> Vec<RuleViolation> {
    let mut found = Vec::new();
    for job in jobs {
        check_job_boundary(job, oci, &mut found);
    }
    found
}

fn check_job_boundary(job: &RenderedJob, oci: bool, found: &mut Vec<RuleViolation>) {
    let code_step = if oci {
        runs_oci_repository_code
    } else {
        runs_repository_code
    };
    let first_code = job.steps.iter().position(code_step);
    check_environment_boundary(job, oci, first_code, code_step, found);
    if job.environment.is_none()
        && let Some(at) = job.steps.iter().position(|step| {
            step.uses
                .as_deref()
                .is_some_and(|uses| uses.contains("login-action"))
        })
    {
        found.push(violation(
            job,
            at,
            "a registry login sits in a job that has no environment",
        ));
    }
    let Some(first) = first_code else {
        return;
    };
    check_code_job_boundary(job, oci, first, found);
}

fn check_environment_boundary(
    job: &RenderedJob,
    oci: bool,
    first_code: Option<usize>,
    code_step: fn(&RenderedStep) -> bool,
    found: &mut Vec<RuleViolation>,
) {
    if job.environment.is_none() {
        return;
    }
    let allow_checkout = job.id == velnor_model::PRIVATE_SOURCES_JOB_NAME && job.no_deployment;
    let env_bad = if oci {
        job.steps.iter().position(|step| {
            code_step(step) || (!allow_checkout && is_action(step, "actions/checkout"))
        })
    } else {
        first_code
    };
    if let Some(at) = env_bad {
        let why = if oci && !code_step(&job.steps[at]) {
            "a job in an environment, which holds credentials, checks out the repository"
        } else {
            "a job in an environment, which holds credentials, runs repository code"
        };
        found.push(violation(job, at, why));
    }
}

fn check_code_job_boundary(
    job: &RenderedJob,
    oci: bool,
    first: usize,
    found: &mut Vec<RuleViolation>,
) {
    if job
        .permissions
        .iter()
        .any(|scope| !CODE_JOB_SCOPES.contains(&(scope.0.as_str(), scope.1.as_str())))
    {
        found.push(violation(
            job,
            first,
            "a job that runs repository code holds a permission beyond actions: read, contents: read and pull-requests: read",
        ));
    }
    if !job.permissions.iter().any(|(name, _)| name == "contents") {
        found.push(violation(
            job,
            first,
            "a job that runs repository code does not state contents: read",
        ));
    }
    if job.env.iter().any(|(name, value)| {
        carries_a_secret(&RenderedStep {
            env: vec![(name.clone(), value.clone())],
            ..RenderedStep::default()
        })
    }) {
        found.push(violation(
            job,
            first,
            "a job that runs repository code has a secret in its job environment",
        ));
    }
    let has_build_push = oci
        && job
            .steps
            .iter()
            .any(|step| is_action(step, "docker/build-push-action"));
    for (index, step) in job.steps.iter().enumerate() {
        let forbidden = if index >= first {
            carries_a_secret(step)
        } else {
            oci && carries_early_oci_secret(step, !has_build_push)
        };
        if forbidden {
            found.push(violation(
                job,
                index,
                "a credential reaches a step at or after the first step that runs repository code",
            ));
        }
    }
}
