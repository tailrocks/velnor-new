// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    Job, MisePlatform, PRIVATE_SOURCES_JOB_NAME, SelfHostedPools, When, WorkflowPlan,
    names_known_github_runner,
};

use crate::release_attest::{GH_LINUX_X64_SHA256_OF_GH_VERSION, GH_VERSION};
use crate::release_steps::run_step;
use crate::rules::{
    RenderedJob, RenderedStep, Rule, RuleViolation, holds_app_token, reads_any_secret,
};

const SAME_REPOSITORY: &str = "(!startsWith(github.event_name, 'pull_request') || github.event.pull_request.head.repo.full_name == github.repository)";

const SAME_REPOSITORY_RUN: &str = "(github.event_name != 'workflow_run' || github.event.workflow_run.head_repository.id == github.event.repository.id)";

pub(crate) fn fork_fence() -> String {
    format!("{SAME_REPOSITORY_RUN} && {SAME_REPOSITORY}")
}

pub(crate) fn fork_runner(job: &Job, plan: &WorkflowPlan) -> Option<String> {
    let hosted_cleanup =
        job.when == When::ClosedPullRequest && names_known_github_runner(job.runs_on.as_str());
    (!(hosted_cleanup || plan.hosted_runners.contains(&job.runs_on)))
        .then(|| plan.fork_runner.to_string())
}

pub(crate) fn move_default_hosted_jobs(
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
        let pool = if job.environment.is_some()
            || writes(job, "contents")
            || holds_app_token(job)
            || reads_any_secret(job)
        {
            pools.credentials
        } else {
            pools.builds
        };
        let os = pools.builds_os.filter(|_| pool == pools.builds);
        if !MisePlatform::is_linux_x64_pool(pool.as_str(), os) {
            violations.push(RuleViolation {
                job: job.id.clone(),
                step: 0,
                rule: Rule::SelfHostedPoolNotX64(pool.to_string()),
            });
        }
        pool.as_str().clone_into(&mut job.runs_on);
        bring_pinned_gh(job);
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

fn bring_pinned_gh(job: &mut RenderedJob) {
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
                "printf '%s  %s/gh.tar.gz\\n' {GH_LINUX_X64_SHA256_OF_GH_VERSION} \"$RUNNER_TEMP\" > \"$RUNNER_TEMP/gh.sha256\""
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Value;
    use velnor_model::{Os, RunnerLabel};

    #[test]
    fn move_default_hosted_jobs_routes_plain_and_credential_jobs() {
        let builds = RunnerLabel::from_static("velnor-box");
        let credentials = RunnerLabel::from_static("ubuntu-26.04-scale-set-publish");
        let pools = SelfHostedPools {
            builds: &builds,
            credentials: &credentials,
            builds_os: Some(Os::Linux),
        };
        let hosted = "ubuntu-26.04";
        let cases = [
            (
                "plain",
                RenderedJob {
                    id: "plain".to_owned(),
                    runs_on: hosted.to_owned(),
                    ..RenderedJob::default()
                },
                builds.as_str(),
            ),
            (
                "environment",
                RenderedJob {
                    id: "environment".to_owned(),
                    environment: Some("release".to_owned()),
                    runs_on: hosted.to_owned(),
                    ..RenderedJob::default()
                },
                credentials.as_str(),
            ),
            (
                "contents-write",
                RenderedJob {
                    id: "contents-write".to_owned(),
                    permissions: vec![("contents".to_owned(), "write".to_owned())],
                    runs_on: hosted.to_owned(),
                    ..RenderedJob::default()
                },
                credentials.as_str(),
            ),
            (
                "app-token",
                RenderedJob {
                    id: "app-token".to_owned(),
                    runs_on: hosted.to_owned(),
                    steps: vec![RenderedStep {
                        run: Some("velnor-ci app-token --owner=acme --repository=tap --permission=actions:write".to_owned()),
                        ..RenderedStep::generated()
                    }],
                    ..RenderedJob::default()
                },
                credentials.as_str(),
            ),
            (
                "secret-reader",
                RenderedJob {
                    id: "secret-reader".to_owned(),
                    runs_on: hosted.to_owned(),
                    steps: vec![RenderedStep {
                        env: vec![("SECRET".to_owned(), Value::Expr("${{ secrets.KEY }}".to_owned()))],
                        run: Some("echo ok".to_owned()),
                        ..RenderedStep::generated()
                    }],
                    ..RenderedJob::default()
                },
                credentials.as_str(),
            ),
        ];

        for (name, job, expected) in cases {
            let mut jobs = [job];
            let result = move_default_hosted_jobs(&mut jobs, hosted, pools);
            assert_eq!(result, Ok(()), "{name}");
            assert_eq!(jobs[0].runs_on, expected, "{name}");
        }
    }
}
