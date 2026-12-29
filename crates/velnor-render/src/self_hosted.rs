// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    Job, MisePlatform, PRIVATE_SOURCES_JOB_NAME, SelfHostedPools, When, WorkflowPlan,
    names_known_github_runner,
};

use crate::release_attest::{gh_program, pinned_gh_steps};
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
    let program = gh_program();
    let uses_gh = job.steps.iter().any(|step| {
        step.run
            .as_deref()
            .is_some_and(|run| run.starts_with("gh ") || run.contains(&program))
    });
    if !uses_gh {
        return;
    }
    let has_install = job.steps.iter().any(|step| {
        step.run
            .as_deref()
            .is_some_and(|run| run.contains("$RUNNER_TEMP/gh.sha256"))
    });
    for step in job.steps.iter_mut().filter(|step| calls_gh(step)) {
        step.run = step.run.take().map(|run| run.replacen("gh", &program, 1));
    }
    if !has_install {
        job.steps.splice(0..0, pinned_gh_steps());
    }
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

    fn run(run: &str) -> RenderedStep {
        RenderedStep {
            run: Some(run.to_owned()),
            ..RenderedStep::generated()
        }
    }

    fn named(job: &RenderedJob, name: &str) -> usize {
        job.steps.iter().filter(|step| step.name == name).count()
    }

    #[test]
    fn a_job_with_an_install_and_another_gh_call_keeps_one_install_and_rewrites_the_call() {
        let expected = format!("{} api \"repos/o/n\"", gh_program());
        let mut job = RenderedJob {
            steps: pinned_gh_steps()
                .into_iter()
                .chain([run("gh api \"repos/o/n\"")])
                .collect(),
            ..RenderedJob::default()
        };
        bring_pinned_gh(&mut job);
        assert_eq!(named(&job, "Download gh"), 1);
        assert_eq!(named(&job, "Verify the gh digest"), 1);
        assert_eq!(
            job.steps.last().and_then(|step| step.run.as_deref()),
            Some(expected.as_str())
        );
    }

    #[test]
    fn a_job_with_only_pinned_verification_keeps_its_one_install() {
        let verify = format!("{} attestation verify dist/SHA256SUMS", gh_program());
        let mut steps = pinned_gh_steps();
        steps.push(run(&verify));
        let len = steps.len();
        let mut job = RenderedJob {
            steps,
            ..RenderedJob::default()
        };
        bring_pinned_gh(&mut job);
        assert_eq!(job.steps.len(), len);
        assert_eq!(named(&job, "Download gh"), 1);
        assert_eq!(named(&job, "Verify the gh digest"), 1);
        assert_eq!(
            job.steps.last().and_then(|step| step.run.as_deref()),
            Some(verify.as_str())
        );
    }

    #[test]
    fn a_job_with_only_a_gh_call_gets_one_install_before_it() {
        let expected = format!("{} api \"repos/o/n\"", gh_program());
        let mut job = RenderedJob {
            steps: vec![run("gh api \"repos/o/n\"")],
            ..RenderedJob::default()
        };
        bring_pinned_gh(&mut job);
        assert_eq!(job.steps.len(), 5);
        assert_eq!(named(&job, "Download gh"), 1);
        assert_eq!(named(&job, "Verify the gh digest"), 1);
        assert_eq!(job.steps[0].name, "Download gh");
        assert_eq!(
            job.steps.last().and_then(|step| step.run.as_deref()),
            Some(expected.as_str())
        );
    }
}
