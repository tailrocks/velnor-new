// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use super::pages::all_pages;
use super::{Awaiting, GateMode};
use crate::error::CiError;
use crate::github::{ApiRunJob, ApiWorkflowRun, GitHub, Repo, run_jobs_path, runs_path};
use crate::image_publish::checks::CI_WORKFLOW;
use crate::job_pages::{JobPages, list_jobs};

pub(super) struct PushEvidence {
    pub(super) jobs: Vec<ApiRunJob>,
    pub(super) names: BTreeSet<String>,
    pub(super) running: bool,
    pub(super) newest_ci_unsuccessful: Option<String>,
}

impl PushEvidence {
    pub(super) fn awaiting(&self, mode: GateMode<'_>) -> Awaiting {
        Awaiting {
            running: self.running,
            missing: mode.wait_for_unfinished,
            newest_ci_unsuccessful: self.newest_ci_unsuccessful.is_some(),
        }
    }

    pub(super) fn ended_message(
        &self,
        sha: &str,
        branch: &str,
        checks: &[String],
    ) -> Option<String> {
        let conclusion = self
            .newest_ci_unsuccessful
            .as_ref()
            .filter(|_| !checks.is_empty())?;
        Some(format!(
            "the CI run of commit {sha} ended ({conclusion}) without the required check {}, so \
             it cannot come. A newer merge can cancel a waiting CI run; the next run on {branch} \
             then includes this commit. To publish this commit itself, re-run its CI and, once that \
             is green, this workflow",
            checks.join(", ")
        ))
    }
}

pub(super) fn push_evidence(
    github: &dyn GitHub,
    repo: &Repo,
    sha: &str,
    repository_id: u64,
    branch: &str,
    (current_run_id, ignore_jobs): (Option<u64>, &[String]),
) -> Result<PushEvidence, CiError> {
    let mut runs: Vec<ApiWorkflowRun> =
        all_pages(github, "workflow runs", |page| runs_path(repo, sha, page))?;
    let own_workflow = current_run_id
        .and_then(|id| runs.iter().find(|run| run.id == id))
        .and_then(|run| run.workflow_id);
    let keep_own = !ignore_jobs.is_empty();
    runs.retain(|run| {
        keep_own
            || (Some(run.id) != current_run_id
                && own_workflow.is_none_or(|workflow| run.workflow_id != Some(workflow)))
    });
    runs.retain(|run| {
        run.event == "push"
            && run.head_sha == sha
            && run
                .head_repository
                .as_ref()
                .is_some_and(|head| head.id == repository_id)
    });
    let mut push = PushEvidence {
        jobs: Vec::new(),
        names: BTreeSet::new(),
        running: false,
        newest_ci_unsuccessful: newest_ci_unsuccessful(&runs, branch),
    };
    for run in &runs {
        let mut jobs = list_jobs::<ApiRunJob>(github, run.id, JobPages::All, |page| {
            run_jobs_path(repo, run.id, page)
        })?;
        let own = keep_own && own_workflow.is_some() && run.workflow_id == own_workflow;
        if own {
            jobs.retain(|job| !ignore_jobs.contains(&job.name));
        }
        push.names.extend(jobs.iter().map(|job| job.name.clone()));
        if run.head_branch.as_deref() == Some(branch) {
            push.running |= if own {
                jobs.iter().any(|job| job.status != "completed")
            } else {
                run.status != "completed"
            };
            push.jobs.extend(jobs);
        }
    }
    Ok(push)
}

fn newest_ci_unsuccessful(runs: &[ApiWorkflowRun], branch: &str) -> Option<String> {
    runs.iter()
        .filter(|run| run.head_branch.as_deref() == Some(branch))
        .filter(|run| {
            run.path.as_deref().and_then(|path| path.split('@').next()) == Some(CI_WORKFLOW)
        })
        .max_by_key(|run| run.id)
        .filter(|run| run.status == "completed" && run.conclusion.as_deref() != Some("success"))
        .map(|run| {
            run.conclusion
                .clone()
                .unwrap_or_else(|| "without a result".to_owned())
        })
}
