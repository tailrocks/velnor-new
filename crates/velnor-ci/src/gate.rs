// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use crate::error::CiError;
use crate::escape::escape;
use crate::github::{
    ApiCommitStatus, ApiCompare, ApiRepo, ApiRunJob, ApiWorkflowRun, GitHub, Repo, compare_path,
    parse, repo_path, run_jobs_path, runs_path, statuses_path,
};
use crate::image_publish::checks::CI_WORKFLOW;

mod exemptions;
mod pages;
mod required;

use crate::job_pages::{JobPages, list_jobs};
use pages::{EmptyPage, all_pages, pages};
use required::required_checks;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub ready: bool,
    pub report: String,
    pub ended: Option<String>,
}

enum Check {
    Passed,
    Waiting(String),
    Failed(String),
    Ended,
}

struct PushEvidence {
    jobs: Vec<ApiRunJob>,
    names: BTreeSet<String>,
    running: bool,
    ci_ended: Option<String>,
}

/// What a missing or unfinished job means: `running` is a push run on the branch that has not completed;
/// `missing` (wait mode) is that a job no push run lists yet may still be listed, so it is awaited for the
/// whole wait window instead of failing after the short grace. `ci_ended` is that the newest CI push run on
/// the branch completed without success: once no run is unfinished, a job none lists cannot come.
#[derive(Clone, Copy)]
struct Awaiting {
    running: bool,
    missing: bool,
    ci_ended: bool,
}

impl PushEvidence {
    fn awaiting(&self, mode: GateMode<'_>) -> Awaiting {
        Awaiting {
            running: self.running,
            missing: mode.wait_for_unfinished,
            ci_ended: self.ci_ended.is_some(),
        }
    }

    fn ended_message(&self, sha: &str, branch: &str, checks: &[String]) -> Option<String> {
        let conclusion = self.ci_ended.as_ref().filter(|_| !checks.is_empty())?;
        Some(format!(
            "the CI run of commit {sha} ended ({conclusion}) without the required check {}, so \
             it cannot come. A newer merge can cancel a waiting CI run; the next run on {branch} \
             then includes this commit. To publish this commit itself, wait until no newer run \
             on {branch} is waiting, because a re-run would cancel it, then re-run the CI of this \
             commit and this workflow after it",
            checks.join(", ")
        ))
    }
}

fn refuse_blank_pr_only(pr_only_checks: &[String]) -> Result<(), CiError> {
    match pr_only_checks
        .iter()
        .position(|name| name.trim().is_empty())
    {
        Some(index) => Err(CiError::new(format!(
            "--pr-only-check #{} is blank; fix pr_only_checks in .velnor/release.toml",
            index + 1
        ))),
        None => Ok(()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateMode<'a> {
    pub verify_exemptions: bool,
    pub wait_for_unfinished: bool,
    pub ignore_jobs: &'a [String],
    pub require_published: Option<&'a str>,
}

impl GateMode<'_> {
    pub const RELEASE: Self = Self {
        verify_exemptions: true,
        wait_for_unfinished: false,
        ignore_jobs: &[],
        require_published: None,
    };
}

pub fn release_gate(
    github: &dyn GitHub,
    repo: &Repo,
    sha: &str,
    pr_only_checks: &[String],
    current_run_id: Option<u64>,
) -> Result<Verdict, CiError> {
    release_gate_with(
        github,
        repo,
        sha,
        pr_only_checks,
        current_run_id,
        GateMode::RELEASE,
    )
}

pub fn verify_exemptions(
    github: &dyn GitHub,
    repo: &Repo,
    pr_only_checks: &[String],
) -> Result<String, CiError> {
    refuse_blank_pr_only(pr_only_checks)?;
    let ApiRepo { default_branch, .. } = parse(&github.get(&repo_path(repo))?, "repository")?;
    required_checks(github, repo, &default_branch, pr_only_checks, true)?;
    Ok(format!(
        "the PR-only checks of {default_branch} sit under a non-bypassable ruleset\n"
    ))
}

pub fn release_gate_with(
    github: &dyn GitHub,
    repo: &Repo,
    sha: &str,
    pr_only_checks: &[String],
    current_run_id: Option<u64>,
    mode: GateMode<'_>,
) -> Result<Verdict, CiError> {
    refuse_blank_pr_only(pr_only_checks)?;
    if sha.len() != 40
        || !sha
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(CiError::new(format!(
            "`{sha}` is not a full lowercase commit SHA"
        )));
    }
    let ApiRepo { id, default_branch } = parse(&github.get(&repo_path(repo))?, "repository")?;
    let required = required_checks(
        github,
        repo,
        &default_branch,
        pr_only_checks,
        mode.verify_exemptions,
    )?;
    let compare: ApiCompare = parse(
        &github.get(&compare_path(repo, &default_branch, sha))?,
        "comparison",
    )?;
    let push = push_evidence(
        github,
        repo,
        sha,
        id,
        &default_branch,
        (current_run_id, mode.ignore_jobs),
    )?;
    let statuses: Vec<ApiCommitStatus> = all_pages(github, "commit statuses", |page| {
        statuses_path(repo, sha, page)
    })?;
    let found = exemptions::check_names(
        github,
        repo,
        sha,
        &required.exempt_sources,
        current_run_id,
        mode.wait_for_unfinished,
    )?;
    let mut report = Vec::new();
    let mut failures = Vec::new();
    match on_branch(&compare, sha, &default_branch) {
        Ok(line) => report.push(line),
        Err(failure) => failures.push(failure),
    }
    let mut ready = true;
    let mut ended = Vec::new();
    for name in &required.names {
        if pr_only_checks.contains(name) {
            ensure_pr_only(name, sha, &push, &found.names, &statuses)?;
            report.push(format!(
                "check {} is explicitly PR-only",
                escape(name, false)
            ));
            continue;
        }
        match with_status(
            judge(name, &push.jobs, push.awaiting(mode), &default_branch),
            &named_states(&statuses, name),
        ) {
            Check::Passed => report.push(format!("check {} passed", escape(name, false))),
            Check::Waiting(state) => {
                ready = false;
                report.push(format!("check {} {state}", escape(name, false)));
            }
            Check::Failed(reason) => failures.push(format!(
                "check {name} did not pass on commit {sha}: {reason}"
            )),
            Check::Ended => {
                ready = false;
                report.push(format!("check {} cannot come", escape(name, false)));
                ended.push(escape(name, false));
            }
        }
    }
    if let Some(job) = mode.require_published {
        match published(job, sha, &push, mode, &default_branch) {
            Ok((done, line)) => {
                ready &= done;
                report.push(line);
            }
            Err(failure) => failures.push(failure),
        }
    }
    if !failures.is_empty() {
        return Err(CiError::new(failures.join("\n")));
    }
    if let Some(message) = &found.unfinished {
        ready = false;
        report.push(message.clone());
    }
    report.push(format!("ready={ready}"));
    let ended = push.ended_message(sha, &default_branch, &ended);
    Ok(Verdict {
        ready,
        report: report.join("\n") + "\n",
        ended,
    })
}

fn on_branch(compare: &ApiCompare, sha: &str, branch: &str) -> Result<String, String> {
    if matches!(compare.status.as_str(), "identical" | "behind") {
        Ok(format!("commit {sha} is on {branch}"))
    } else {
        Err(format!(
            "commit {sha} is not on the default branch {branch} (comparison: {})",
            compare.status
        ))
    }
}

fn named_states<'a>(statuses: &'a [ApiCommitStatus], name: &str) -> Vec<&'a str> {
    statuses
        .iter()
        .filter(|status| status.context.to_lowercase() == name.to_lowercase())
        .map(|status| status.state.as_str())
        .collect()
}

fn ensure_pr_only(
    name: &str,
    sha: &str,
    push: &PushEvidence,
    check_names: &BTreeSet<String>,
    statuses: &[ApiCommitStatus],
) -> Result<(), CiError> {
    if push.names.contains(name)
        || check_names.contains(&name.to_lowercase())
        || !named_states(statuses, name).is_empty()
    {
        return Err(CiError::new(format!(
            "PR-only check {name} has a push job or commit status or check run on commit {sha}"
        )));
    }
    Ok(())
}

fn published(
    job: &str,
    sha: &str,
    push: &PushEvidence,
    mode: GateMode<'_>,
    branch: &str,
) -> Result<(bool, String), String> {
    let awaiting = Awaiting {
        ci_ended: false,
        ..push.awaiting(mode)
    };
    match judge(job, &push.jobs, awaiting, branch) {
        Check::Passed => Ok((true, format!("the push run published through {job}"))),
        Check::Waiting(state) => Ok((false, format!("the publish job {job} {state}"))),
        Check::Failed(reason) => Err(format!(
            "the image of commit {sha} was not published: {job}: {reason}; re-run the push workflow of that commit"
        )),
        Check::Ended => Err(format!(
            "the image of commit {sha} was not published: {job} cannot come; re-run the push workflow of that commit"
        )),
    }
}

fn push_evidence(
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
        ci_ended: ci_ended(&runs, branch),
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

fn ci_ended(runs: &[ApiWorkflowRun], branch: &str) -> Option<String> {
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

pub fn check_tag(version: &str, tag: &str) -> Result<String, CiError> {
    let legacy = format!("rust-ci-v{version}");
    let current = format!("tools-v{version}");
    if tag == legacy || tag == current {
        Ok(format!("tag {tag} names version {version}\n"))
    } else {
        Err(CiError::new(format!(
            "tag {tag} must be {legacy} or {current}, because this program is version {version}"
        )))
    }
}

fn with_status(by_jobs: Check, states: &[&str]) -> Check {
    if let Check::Failed(reason) = by_jobs {
        return Check::Failed(reason);
    }
    if let Some(state) = states
        .iter()
        .find(|state| !matches!(**state, "success" | "pending"))
    {
        return Check::Failed(format!("its commit status is {state}"));
    }
    if states.contains(&"pending") {
        return Check::Waiting("has a pending commit status".to_owned());
    }
    by_jobs
}

fn judge(name: &str, jobs: &[ApiRunJob], awaiting: Awaiting, branch: &str) -> Check {
    let ours: Vec<&ApiRunJob> = jobs
        .iter()
        .filter(|job| job.name == name && job.conclusion.as_deref() != Some("skipped"))
        .collect();
    if ours.is_empty() {
        let listed = jobs.iter().any(|job| job.name == name);
        return if !listed && awaiting.missing && !awaiting.running && awaiting.ci_ended {
            Check::Ended
        } else if awaiting.running || (awaiting.missing && !listed) {
            Check::Waiting("has not started".to_owned())
        } else if listed {
            Check::Failed("it concluded skipped".to_owned())
        } else {
            Check::Failed(format!("no job of a push run on {branch} reports it"))
        };
    }
    if let Some(job) = ours
        .iter()
        .find(|job| job.status == "completed" && job.conclusion.as_deref() != Some("success"))
    {
        return Check::Failed(format!(
            "it concluded {}",
            job.conclusion.as_deref().unwrap_or("without a result")
        ));
    }
    match ours.iter().find(|job| job.status != "completed") {
        Some(job) => Check::Waiting(format!("is {}", job.status)),
        None => Check::Passed,
    }
}
