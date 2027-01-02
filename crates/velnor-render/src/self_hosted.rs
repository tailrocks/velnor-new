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

// The merge queue only synthesizes `gh-readonly-queue/<base>/pr-<n>-<sha>` refs in this
// repository, and the ref ends with the queued head commit (`github.sha`). Anything else
// naming `merge_group` is a fork head and stays fenced to the hosted fork runner.
const MERGE_GROUP_QUEUE: &str = "(github.event_name != 'merge_group' || (contains(github.ref, 'gh-readonly-queue/') && endsWith(github.ref, github.sha)))";

const SAME_REPOSITORY_RUN: &str = "(github.event_name != 'workflow_run' || github.event.workflow_run.head_repository.id == github.event.repository.id)";

pub(crate) fn fork_fence() -> String {
    format!("{SAME_REPOSITORY_RUN} && {SAME_REPOSITORY} && {MERGE_GROUP_QUEUE}")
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
    let program = gh_program();
    let calls_gh = |step: &RenderedStep| {
        step.run
            .as_deref()
            .is_some_and(|run| run.starts_with("gh "))
    };
    let uses_gh = job.steps.iter().any(|step| {
        step.run
            .as_deref()
            .is_some_and(|run| run.starts_with("gh ") || run.starts_with(&program))
    });
    if !uses_gh {
        return;
    }
    let pinned = pinned_gh_steps();
    let has_install = pinned.iter().all(|wanted| {
        job.steps.iter().any(|step| {
            step.name == wanted.name && step.run == wanted.run && step.env == wanted.env
        })
    });
    for step in job.steps.iter_mut().filter(|step| calls_gh(step)) {
        step.run = step.run.take().map(|run| {
            let rest = run.strip_prefix("gh ").unwrap_or_default();
            format!("{program} {rest}")
        });
    }
    if !has_install {
        job.steps.splice(0..0, pinned);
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

    fn moved(steps: Vec<RenderedStep>) -> RenderedJob {
        let builds = RunnerLabel::from_static("velnor-box");
        let credentials = RunnerLabel::from_static("ubuntu-26.04-scale-set-publish");
        let pools = SelfHostedPools {
            builds: &builds,
            credentials: &credentials,
            builds_os: Some(Os::Linux),
        };
        let hosted = "ubuntu-26.04";
        let mut jobs = vec![RenderedJob {
            id: "probe".to_owned(),
            runs_on: hosted.to_owned(),
            steps,
            ..RenderedJob::default()
        }];
        assert_eq!(move_default_hosted_jobs(&mut jobs, hosted, pools), Ok(()));
        jobs.remove(0)
    }

    fn assert_prepended(job: &RenderedJob, pinned: &[RenderedStep], call: usize) {
        assert!(job.steps.len() > pinned.len(), "{}", job.steps.len());
        assert_eq!(&job.steps[..pinned.len()], pinned);
        let run = job.steps[call].run.as_deref().unwrap_or_default();
        assert!(run.starts_with(&format!("{} ", gh_program())), "{run}");
        assert!(!run.starts_with("gh "), "{run}");
    }

    #[test]
    fn a_decoy_sha256_step_does_not_replace_the_pinned_gh_install() {
        let pinned = pinned_gh_steps();
        let decoy = run("echo \"$RUNNER_TEMP/gh.sha256\"");
        let job = moved(vec![decoy.clone(), run("gh api \"repos/o/n\"")]);
        assert_eq!(job.steps.len(), 6);
        assert_prepended(&job, &pinned, 5);
        assert_eq!(job.steps[4], decoy);
        assert_eq!(
            job.steps
                .iter()
                .filter(|step| step.run == pinned[0].run)
                .count(),
            1
        );
    }

    #[test]
    fn a_spoofed_download_step_does_not_replace_the_pinned_gh_install() {
        let pinned = pinned_gh_steps();
        let spoofed = RenderedStep {
            name: "Download gh".to_owned(),
            run: Some("echo \"$RUNNER_TEMP/gh.sha256\"".to_owned()),
            ..RenderedStep::generated()
        };
        let job = moved(vec![spoofed.clone(), run("gh api \"repos/o/n\"")]);
        assert_eq!(job.steps.len(), 6);
        assert_prepended(&job, &pinned, 5);
        assert_eq!(job.steps[4], spoofed);
        assert_eq!(
            job.steps
                .iter()
                .filter(|step| step.name == "Download gh" && step.run == pinned[0].run)
                .count(),
            1
        );
    }

    #[test]
    fn a_partial_install_gets_the_missing_pinned_gh_steps_before_the_call() {
        let pinned = pinned_gh_steps();
        let verify = pinned[2].clone();
        let job = moved(vec![verify.clone(), run("gh api \"repos/o/n\"")]);
        assert_eq!(job.steps.len(), 6);
        assert_prepended(&job, &pinned, 5);
        assert_eq!(job.steps[4], verify);
    }

    #[test]
    fn a_program_path_in_data_does_not_add_the_pinned_gh_install() {
        let data = run(&format!("echo {}", gh_program()));
        let job = moved(vec![data.clone()]);
        assert_eq!(job.steps.len(), 1);
        assert_eq!(job.steps[0], data);
    }
}
