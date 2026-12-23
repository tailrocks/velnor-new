// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;
use velnor_model::CARRY_VERDICT_STEP;

use crate::error::CiError;
use crate::github::{
    ApiPage, ApiRule, GitHub, Repo, compare_path, encode, parse, rules_path, run_jobs_path,
};
use crate::job_pages::{JobPages, list_jobs};
use crate::merge_group::{commit, workflow_file};
use crate::private_token::parse_queue_ref;
use crate::verdict::{
    Evidence, JobEvidence, Refusal, Reusable, Reuse, RunEvidence, VerdictMatch, decide,
};
use crate::verdict_pull::{PullIdentity, Repository};
use crate::verdict_runs::{PullRun, RunJob, newest_first};

const RULE_PAGES: u32 = 5;
const MAX_CARRIED_RUNS: usize = 30;
const NON_FAST_FORWARD: &str = "non_fast_forward";

fn carried_run(jobs: &[JobEvidence], required: &str) -> bool {
    let Some(job) = jobs.iter().find(|job| job.name == required) else {
        return false;
    };
    let shaped = carry_shaped(jobs, required);
    job.steps.iter().any(|(name, conclusion)| {
        name == CARRY_VERDICT_STEP
            && conclusion
                .as_deref()
                .is_some_and(|text| text != "skipped" && (text != "cancelled" || shaped))
    })
}

fn carry_shaped(jobs: &[JobEvidence], required: &str) -> bool {
    let mut others = jobs
        .iter()
        .filter(|other| other.name != required)
        .peekable();
    others.peek().is_some() && others.all(|other| other.conclusion.as_deref() == Some("skipped"))
}

#[derive(Debug)]
pub struct Context {
    pub repository: String,
    pub workflow_ref: String,
    pub head_ref: String,
    pub base_sha: String,
    pub required: String,
    pub server_url: String,
}

pub trait Artifacts {
    fn verdict_text(&self, repo: &Repo, run: u64) -> Result<String, CiError>;
}

#[derive(Deserialize)]
struct Pull {
    head: PullHead,
    base: PullBase,
}

#[derive(Deserialize)]
struct PullHead {
    sha: String,
    repo: Option<Repository>,
}

#[derive(Deserialize)]
struct PullBase {
    sha: String,
    repo: Repository,
}

#[derive(Deserialize)]
struct Comparison {
    behind_by: u64,
}

#[derive(Deserialize)]
struct Commit {
    tree: Tree,
}

#[derive(Deserialize)]
struct Tree {
    sha: String,
}

#[must_use]
pub fn pull_path(repo: &Repo, number: u64) -> String {
    format!("/repos/{repo}/pulls/{number}")
}

#[must_use]
pub fn commit_path(repo: &Repo, sha: &str) -> String {
    format!("/repos/{repo}/git/commits/{sha}")
}

#[must_use]
pub fn pull_request_runs_path(repo: &Repo, workflow_file: &str, sha: &str) -> String {
    format!(
        "/repos/{repo}/actions/workflows/{}/runs?head_sha={sha}&event=pull_request&per_page=100",
        encode(workflow_file)
    )
}

fn read<T: serde::de::DeserializeOwned>(
    github: &dyn GitHub,
    path: &str,
    what: &'static str,
) -> Result<T, Refusal> {
    let unreadable = |error: CiError| Refusal::Unreadable {
        what,
        reason: error.to_string(),
    };
    parse(&github.get(path).map_err(unreadable)?, what).map_err(unreadable)
}

fn forbids_force_push(github: &dyn GitHub, repo: &Repo, branch: &str) -> Result<bool, Refusal> {
    for page in 1..=RULE_PAGES {
        let rules: Vec<ApiRule> = read(github, &rules_path(repo, branch, page), "branch rules")?;
        if rules.iter().any(|rule| rule.kind == NON_FAST_FORWARD) {
            return Ok(true);
        }
        if rules.len() < 100 {
            break;
        }
    }
    Ok(false)
}

fn jobs_of(github: &dyn GitHub, repo: &Repo, run: u64) -> Result<Vec<JobEvidence>, Refusal> {
    let jobs = list_jobs::<RunJob>(github, run, JobPages::Verdict, |page| {
        run_jobs_path(repo, run, page)
    })
    .map_err(|error| Refusal::Unreadable {
        what: "jobs",
        reason: error.to_string(),
    })?;
    Ok(jobs.into_iter().map(RunJob::evidence).collect())
}

fn passed_run(
    github: &dyn GitHub,
    repo: &Repo,
    file: &str,
    head: &str,
    pull: &PullIdentity,
    required: &str,
) -> Result<Option<(u64, Vec<JobEvidence>)>, Refusal> {
    let page: ApiPage<PullRun> = read(
        github,
        &pull_request_runs_path(repo, file, head),
        "workflow runs",
    )?;
    let runs = newest_first(&page, head, pull).map_err(|error| Refusal::Unreadable {
        what: "workflow runs",
        reason: error.to_string(),
    })?;
    let mut carried = 0;
    for run in runs {
        if !pull.owns(&run.pull_requests, run.head_repository.as_ref()) {
            return Err(Refusal::Unreadable {
                what: "workflow runs",
                reason: format!(
                    "run {} does not list this pull request, head repository and base as its single pull request, so its class cannot be told",
                    run.id
                ),
            });
        }
        let jobs = jobs_of(github, repo, run.id)?;
        run.same_attempt(&jobs)
            .map_err(|error| Refusal::Unreadable {
                what: "jobs",
                reason: error.to_string(),
            })?;
        if jobs.iter().filter(|job| job.name == required).count() > 1 {
            return Ok(None);
        }
        if carried_run(&jobs, required) {
            carried += 1;
            if carried > MAX_CARRIED_RUNS {
                break;
            }
            continue;
        }
        if run.status != "completed" {
            return Err(Refusal::Unreadable {
                what: "workflow runs",
                reason: "a newer run of this pull request has no verdict yet".to_owned(),
            });
        }
        let passed = jobs
            .iter()
            .any(|job| job.name == required && job.conclusion.as_deref() == Some("success"));
        return Ok((passed && run.run_started_at.is_some()).then_some((run.id, jobs)));
    }
    Ok(None)
}

pub fn gather(
    github: &dyn GitHub,
    artifacts: &dyn Artifacts,
    context: &Context,
) -> Result<Evidence, Refusal> {
    let entry = parse_queue_ref(&context.head_ref)
        .map_err(|error| Refusal::NotAQueueEntry(error.to_string()))?;
    let repo = Repo::parse(&context.repository).map_err(|error| Refusal::Unreadable {
        what: "the repository",
        reason: error.to_string(),
    })?;
    let file = workflow_file(&context.repository, &context.workflow_ref).ok_or_else(|| {
        Refusal::Unreadable {
            what: "the workflow",
            reason: "GITHUB_WORKFLOW_REF does not name a workflow of this repository".to_owned(),
        }
    })?;
    let pull: Pull = read(github, &pull_path(&repo, entry.number), "the pull request")?;
    if !commit(&pull.head.sha) || !commit(&pull.base.sha) {
        return Err(Refusal::Unreadable {
            what: "the pull request",
            reason: "its head or base sha is not a commit sha".to_owned(),
        });
    }
    let same_repository = pull.head.repo.as_ref().is_some_and(|head_repo| {
        head_repo
            .full_name
            .eq_ignore_ascii_case(&context.repository)
    });
    if !same_repository {
        return Err(Refusal::ForkPullRequest);
    }
    let head = pull.head.sha.to_ascii_lowercase();
    let comparison: Comparison = read(
        github,
        &compare_path(&repo, &context.base_sha, &head),
        "the comparison",
    )?;
    let commit: Commit = read(github, &commit_path(&repo, &head), "the head commit")?;
    let forbids = forbids_force_push(github, &repo, &entry.base)?;
    let identity = pull.head.repo.as_ref().map(|head_repo| {
        PullIdentity::new(
            entry.number,
            &pull.base.repo.full_name,
            &pull.base.sha,
            &head_repo.full_name,
        )
    });
    let run = identity
        .map(|identity| passed_run(github, &repo, file, &head, &identity, &context.required))
        .transpose()?
        .flatten()
        .map(|(id, jobs)| RunEvidence {
            url: format!("{}/{repo}/actions/runs/{id}", context.server_url),
            jobs,
            verdict: artifacts
                .verdict_text(&repo, id)
                .map_err(|error| error.to_string())
                .and_then(|text| VerdictMatch::parse(&text)),
        });
    Ok(Evidence {
        same_repository,
        head_tree: commit.tree.sha,
        behind_by: comparison.behind_by,
        target: entry.base,
        forbids_force_push: forbids,
        run,
    })
}

pub fn evaluate(
    github: &dyn GitHub,
    artifacts: &dyn Artifacts,
    context: &Context,
    own: &VerdictMatch,
    reusable: &[Reusable],
) -> Result<Reuse, Refusal> {
    decide(&gather(github, artifacts, context)?, own, reusable)
}
