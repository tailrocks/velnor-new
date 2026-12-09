// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! What the self-hosted runner options change in rendered jobs.

use velnor_model::{
    MisePlatform, Os, PRIVATE_SOURCES_JOB_NAME, REFUSED_FORK_RUNNER, SelfHostedPools,
};

use crate::release_attest::{GH_LINUX_X64_SHA256, GH_VERSION};
use crate::release_steps::run_step;
use crate::rules::{RenderedJob, RenderedStep, Rule, RuleViolation};

/// True for every event except a pull request from a fork.
const SAME_REPOSITORY: &str = "(!startsWith(github.event_name, 'pull_request') || github.event.pull_request.head.repo.full_name == github.repository)";
const SAME_OR_PRIVATE_REPOSITORY: &str = "(!startsWith(github.event_name, 'pull_request') || github.event.pull_request.head.repo.full_name == github.repository || github.event.repository.visibility == 'private')";

pub(crate) fn fork_fence(fork_runner: Option<&str>) -> &'static str {
    if fork_runner == Some(REFUSED_FORK_RUNNER) {
        SAME_OR_PRIVATE_REPOSITORY
    } else {
        SAME_REPOSITORY
    }
}

/// Moves the jobs of the built-in hosted default to a self-hosted pool. A job that holds a
/// credential, in an environment or as `contents: write`, goes to the credential pool.
/// A job that signs an identity stays, and `private-sources` moves only by its own key.
/// Every job of the default is a linux x64 job, so a pool whose label or `os` names another
/// platform is refused.
pub(crate) fn move_hosted_jobs(
    jobs: &mut [RenderedJob],
    hosted: &str,
    pools: SelfHostedPools<'_>,
) -> Result<(), Vec<RuleViolation>> {
    let writes = |job: &RenderedJob, wanted: &str| {
        job.permissions
            .iter()
            .any(|(scope, level)| scope == wanted && level == "write")
    };
    let mut violations = Vec::new();
    for job in jobs {
        if job.runs_on != hosted
            || writes(job, "id-token")
            || writes(job, "attestations")
            || job.id == PRIVATE_SOURCES_JOB_NAME
        {
            continue;
        }
        let pool = if job.environment.is_some() || writes(job, "contents") {
            pools.credentials
        } else {
            pools.builds
        };
        let os = pools.builds_os.filter(|_| pool == pools.builds);
        if os.is_some_and(|os| os != Os::Linux)
            || MisePlatform::runner(pool.as_str())
                .is_some_and(|platform| platform.lock_key() != "linux-x64")
        {
            violations.push(RuleViolation {
                job: job.id.clone(),
                step: 0,
                rule: Rule::SelfHostedPoolNotX64(pool.to_string()),
            });
        }
        pool.as_str().clone_into(&mut job.runs_on);
        bring_gh(job);
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

/// A GitHub-hosted image has `gh`; a self-hosted one need not. A job that calls it downloads
/// the pinned release, checks its digest and calls that copy. A job that holds the release
/// App key may use no mise action, so this is the way it already gets release-plz.
fn bring_gh(job: &mut RenderedJob) {
    let calls_gh = |step: &RenderedStep| {
        step.run
            .as_deref()
            .is_some_and(|run| run.starts_with("gh "))
    };
    if !job.steps.iter().any(calls_gh) {
        return;
    }
    let name = format!("gh_{GH_VERSION}_linux_amd64");
    let program = format!("\"$RUNNER_TEMP/{name}/bin/gh\"");
    for step in job.steps.iter_mut().filter(|step| calls_gh(step)) {
        step.run = step.run.take().map(|run| run.replacen("gh", &program, 1));
    }
    let install = [
        (
            "Download gh",
            format!(
                "curl --fail --silent --show-error --location --output \"$RUNNER_TEMP/gh.tar.gz\" https://github.com/cli/cli/releases/download/v{GH_VERSION}/{name}.tar.gz"
            ),
        ),
        (
            "Write the gh digest",
            format!(
                "printf '%s  %s/gh.tar.gz\\n' {GH_LINUX_X64_SHA256} \"$RUNNER_TEMP\" > \"$RUNNER_TEMP/gh.sha256\""
            ),
        ),
        (
            "Verify the gh digest",
            "sha256sum --check \"$RUNNER_TEMP/gh.sha256\"".to_owned(),
        ),
        (
            "Unpack gh",
            format!(
                "tar --extract --gzip --file \"$RUNNER_TEMP/gh.tar.gz\" --directory \"$RUNNER_TEMP\" {name}/bin/gh"
            ),
        ),
    ];
    job.steps.splice(
        0..0,
        install
            .into_iter()
            .map(|(step, run)| run_step(step, run, Vec::new())),
    );
}
