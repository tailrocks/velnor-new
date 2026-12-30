// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod secrets;

use crate::rules::{RenderedJob, RenderedStep, Rule, RuleViolation};

pub(crate) use secrets::is_hub_pull_login;
use secrets::{
    carries_a_secret, carries_early_oci_secret, is_login_action, job_env_or_container_has_secret,
};

const METACHARS: &[&str] = &[";", "&", "|", "$(", "`", "<(", ">(", "\n", "\r"];
const TRUSTED_HELPER_SUBCOMMANDS: &[&str] = &[
    "app-token",
    "crates-mirror",
    "fetch",
    "mbx-store",
    "private-token-allowed",
    "revoke-token",
    "sources budget",
    "sources hold",
    "sources keygen",
    "sources open",
    "sources seal",
    "sources stage",
    "image advance",
    "image authorize",
    "image buildkit",
    "image changes",
    "image cpu-flags",
    "image gate",
    "image ghcr-preflight",
    "image preflight",
    "image promote",
    "image push-oci",
    "image seal",
    "image stage",
    "image sysroot",
    "image verify",
    "image verify-pinned",
];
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
            .is_some_and(|uses| uses.trim().starts_with("./"))
}

fn action_name(step: &RenderedStep) -> Option<&str> {
    step.uses.as_deref().map(|uses| {
        uses.split('@')
            .next()
            .unwrap_or(uses)
            .trim()
            .trim_end_matches('/')
            .trim()
    })
}

fn is_action(step: &RenderedStep, expected: &str) -> bool {
    action_name(step).is_some_and(|name| name.eq_ignore_ascii_case(expected))
}

fn is_trusted_guard_or_report(run: &str) -> bool {
    (run.starts_with("chmod 0755 ") && !run.contains(['$', '>', '<', '\'', '"', '\\']))
        || (run.starts_with("[[ \"$REF_NAME\" =~ ^") && run.ends_with("$ ]]"))
        || run.starts_with("echo \"::error title=Image::")
        || run.starts_with("echo \"::notice title=Image::")
        || (run.starts_with("echo \"The ")
            && run.contains(" tag was not moved by this run: the tip of ")
            && run.ends_with(
                " has no image in every registry, so only sha-$COMMIT was pushed.\" >> \"$GITHUB_STEP_SUMMARY\"",
            ))
        || run == "echo \"hash=$SOURCES_LOCKS\" >> \"$GITHUB_OUTPUT\""
        || (run.starts_with("echo \"version=${REF_NAME#")
            && run.ends_with("}\" >> \"$GITHUB_OUTPUT\""))
        || run == "echo \"MBX_CACHE_DIR=$RUNNER_TEMP/mbx\" >> \"$GITHUB_ENV\""
        || run == "echo \"MBX_SHARE_OUT_DIR=0\" >> \"$GITHUB_ENV\""
        || run == "printf '%s@%s source=%s compile-checkout=%s tree=%s image-run=%s artifact=%s\\n' \"$IMAGE\" \"$DIGEST\" \"$SOURCE\" \"$CHECKOUT\" \"$TREE\" \"$RUN\" \"$ARTIFACT\" >> \"$GITHUB_STEP_SUMMARY\""
        || run.starts_with("curl --fail --silent --show-error --location --output \"$RUNNER_TEMP/gh.tar.gz\" https://github.com/cli/cli/releases/download/")
        || (run.starts_with("printf '%s  %s/gh.tar.gz\\n' ")
            && run.ends_with("> \"$RUNNER_TEMP/gh.sha256\""))
        || run.starts_with("tar --extract --gzip --file \"$RUNNER_TEMP/gh.tar.gz\" --directory \"$RUNNER_TEMP\" ")
}

fn trusted_oci_run(raw: &str) -> bool {
    let run = raw.trim();
    if METACHARS.iter().any(|bad| run.contains(bad)) {
        return false;
    }
    if let Some(rest) = run
        .strip_prefix(". \"$VELNOR_EXEC\" ")
        .or_else(|| run.strip_prefix("velnor-ci "))
    {
        return TRUSTED_HELPER_SUBCOMMANDS.iter().any(|sub| {
            rest.strip_prefix(sub)
                .is_some_and(|tail| tail.is_empty() || tail.starts_with(' '))
        });
    }
    matches!(
        run,
        "true"
            | "false"
            | "eval \"$VELNOR_HELPER_INSTALL_TOOLS\""
            | "eval \"$VELNOR_HELPER_INSTALL_LAUNCHER\""
            | "rustup target add x86_64-unknown-linux-gnu"
            | "echo \"$IMAGE $DIGEST\" >> \"$GITHUB_STEP_SUMMARY\""
            | "sha256sum --check \"$RUNNER_TEMP/gh.sha256\""
    ) || is_trusted_guard_or_report(run)
}

fn runs_oci_repository_code(step: &RenderedStep) -> bool {
    step.run.as_deref().is_some_and(|run| !trusted_oci_run(run))
        || step
            .uses
            .as_deref()
            .is_some_and(|uses| uses.trim().starts_with("./"))
        || is_action(step, "docker/build-push-action")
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
    if job.environment.is_none() {
        check_login_without_environment(job, found);
    }
    if oci && first_code.is_none() && job_env_or_container_has_secret(job) {
        found.push(violation(
            job,
            0,
            "a job has a secret in its job environment or container configuration",
        ));
    }
    let Some(first) = first_code else {
        return;
    };
    check_code_job_boundary(job, oci, first, found);
}

fn check_login_without_environment(job: &RenderedJob, found: &mut Vec<RuleViolation>) {
    let push_only = runs_only_on_a_branch_push(job);
    for (at, step) in job.steps.iter().enumerate() {
        if !is_login_action(step) || (push_only && is_hub_pull_login(step)) {
            continue;
        }
        let why = if is_hub_pull_login(step) {
            "the Docker Hub pull login sits in a job that does not require a push to a branch"
        } else {
            "a registry login sits in a job that has no environment"
        };
        found.push(violation(job, at, why));
    }
}

fn runs_only_on_a_branch_push(job: &RenderedJob) -> bool {
    let Some(condition) = job
        .condition
        .as_deref()
        .and_then(|text| text.strip_prefix("${{ "))
        .and_then(|text| text.strip_suffix(" }}"))
        .filter(|text| !text.contains("||"))
    else {
        return false;
    };
    let terms: Vec<&str> = condition.split("&&").map(str::trim).collect();
    if terms
        .iter()
        .any(|term| *term != "!cancelled()" && term.contains(['(', ')', '!']))
    {
        return false;
    }
    terms.contains(&"github.event_name == 'push'")
        && terms
            .iter()
            .any(|term| term.starts_with("github.ref == 'refs/heads/"))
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
    let allow_checkout = job.id == velnor_model::PRIVATE_SOURCES_JOB_NAME
        && job.no_deployment
        && !job
            .environment
            .as_deref()
            .is_some_and(|env| env.eq_ignore_ascii_case(crate::image::IMAGE_ENVIRONMENT));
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
    if job_env_or_container_has_secret(job) {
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
            oci && !is_hub_pull_login(step) && carries_early_oci_secret(step, !has_build_push)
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
