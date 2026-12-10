// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cmp::Reverse;
use std::collections::BTreeMap;

use serde::Deserialize;
use velnor_model::CARRY_VERDICT_STEP;

use crate::error::CiError;
use crate::github::{ApiJobs, ApiPage, GitHub, Repo, parse, run_jobs_path};
use crate::verdict::JobEvidence;
use crate::verdict_gather::pull_request_runs_path;
use crate::verdict_pull::{HeadRepository, Linked, PullIdentity, null_as_empty};

pub const MAX_CARRIED_RUNS: usize = 30;

#[derive(Debug, Deserialize)]
struct Run {
    id: u64,
    status: String,
    event: String,
    head_sha: String,
    #[serde(default, rename = "run_attempt")]
    attempt: u32,
    #[serde(rename = "run_started_at")]
    started: Option<String>,
    html_url: Option<String>,
    #[serde(default, deserialize_with = "null_as_empty")]
    pull_requests: Vec<Linked>,
    head_repository: Option<HeadRepository>,
}

#[derive(Debug, Clone)]
enum Verdict {
    Missing,
    Open,
    Done(String),
}

#[derive(Debug, Clone)]
enum Kind {
    Carry,
    Real(Verdict),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Carry {
    Success(String),
    Running(String),
}

#[must_use]
pub fn carried_run(jobs: &[JobEvidence], required: &str) -> bool {
    let Some(job) = jobs.iter().find(|job| job.name == required) else {
        return false;
    };
    let step_ran = job.steps.iter().any(|(name, conclusion)| {
        name == CARRY_VERDICT_STEP && conclusion.as_deref().is_some_and(|text| text != "skipped")
    });
    let mut others = jobs
        .iter()
        .filter(|other| other.name != required)
        .peekable();
    step_ran
        || (others.peek().is_some()
            && others.all(|other| other.conclusion.as_deref() == Some("skipped")))
}

pub fn delays(initial: u64) -> impl Iterator<Item = u64> {
    (0_u32..).map(move |poll| initial.saturating_mul(1_u64 << poll.min(2)))
}

pub struct Carrier<'a> {
    github: &'a dyn GitHub,
    repo: Repo,
    file: String,
    head: String,
    pull: PullIdentity,
    check: String,
    own: u64,
    classified: BTreeMap<u64, Kind>,
}

impl std::fmt::Debug for Carrier<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Carrier")
            .field("head", &self.head)
            .field("own", &self.own)
            .finish_non_exhaustive()
    }
}

impl<'a> Carrier<'a> {
    #[must_use]
    pub fn new(
        github: &'a dyn GitHub,
        repo: Repo,
        file: String,
        head: String,
        pull: PullIdentity,
        check: String,
        own: u64,
    ) -> Self {
        Self {
            github,
            repo,
            file,
            head,
            pull,
            check,
            own,
            classified: BTreeMap::new(),
        }
    }

    fn kind(&mut self, run: &Run) -> Result<Kind, CiError> {
        if let Some(kind) = self.classified.get(&run.id) {
            return Ok(kind.clone());
        }
        let body = self.github.get(&run_jobs_path(&self.repo, run.id, 1))?;
        let listed: ApiJobs = parse(&body, "run jobs")?;
        if listed.total_count > listed.jobs.len() {
            return Err(CiError::new(format!(
                "run {} has {} jobs and one page lists {}, so the {} job cannot be told apart",
                run.id,
                listed.total_count,
                listed.jobs.len(),
                self.check
            )));
        }
        let jobs: Vec<JobEvidence> = listed
            .jobs
            .into_iter()
            .map(|job| JobEvidence {
                name: job.name,
                attempt: 0,
                conclusion: job.conclusion,
                steps: job
                    .steps
                    .into_iter()
                    .map(|step| (step.name, step.conclusion))
                    .collect(),
            })
            .collect();
        if jobs.iter().filter(|job| job.name == self.check).count() > 1 {
            return Err(CiError::new(format!(
                "run {} has more than one job named {}, so its verdict cannot be told",
                run.id, self.check
            )));
        }
        let kind = if carried_run(&jobs, &self.check) {
            Kind::Carry
        } else {
            Kind::Real(
                jobs.iter()
                    .find(|job| job.name == self.check)
                    .map_or(Verdict::Missing, |job| {
                        job.conclusion.clone().map_or(Verdict::Open, Verdict::Done)
                    }),
            )
        };
        if matches!(kind, Kind::Carry) || run.status == "completed" {
            self.classified.insert(run.id, kind.clone());
        }
        Ok(kind)
    }

    pub fn step(&mut self) -> Result<Carry, CiError> {
        let body = self
            .github
            .get(&pull_request_runs_path(&self.repo, &self.file, &self.head))?;
        let page: ApiPage<Run> = parse(&body, "workflow runs")?;
        if page.total_count > page.items.len() {
            return Err(CiError::new(format!(
                "this commit has {} runs of this workflow and one page lists {}, so the newest real run cannot be told; push a new commit",
                page.total_count,
                page.items.len()
            )));
        }
        let mut runs: Vec<&Run> = page
            .items
            .iter()
            .filter(|run| {
                run.event == "pull_request" && run.head_sha == self.head && run.id != self.own
            })
            .collect();
        runs.sort_by_key(|run| {
            Reverse((
                run.started.is_none(),
                run.started.clone(),
                run.id,
                run.attempt,
            ))
        });
        let mut skipped = 0;
        for run in runs {
            let Kind::Real(verdict) = self.kind(run)? else {
                skipped += 1;
                if skipped > MAX_CARRIED_RUNS {
                    return Err(CiError::new(format!(
                        "more than {MAX_CARRIED_RUNS} runs of this commit only carried a verdict, so no real {} run is reached; push a new commit",
                        self.check
                    )));
                }
                continue;
            };
            let url = run.html_url.clone().unwrap_or_else(|| run.id.to_string());
            if !self
                .pull
                .owns(&run.pull_requests, run.head_repository.as_ref())
            {
                return Err(CiError::new(format!(
                    "the newest real run of this commit is not of this pull request, head repository and base (it lists no matching single pull request, for example a fork, a sibling pull request or a reopened pull request), so no verdict is carried; push a commit or add the ci:run label again for a real run: {url}"
                )));
            }
            if run.attempt > 1 {
                return Err(CiError::new(format!(
                    "the newest real run of this pull request is a re-run (attempt {}), and the base it tested is not recorded, so no verdict is carried; push a commit or add the ci:run label again for a real run: {}",
                    run.attempt, url
                )));
            }
            if run.status != "completed" || run.started.is_none() {
                return Ok(Carry::Running(url));
            }
            return match verdict {
                Verdict::Missing => Err(CiError::new(format!(
                    "the newest real run of this commit has no {} job: {url}",
                    self.check
                ))),
                Verdict::Open => Err(CiError::new(format!(
                    "the {} job of the newest real run has no conclusion: {url}",
                    self.check
                ))),
                Verdict::Done(conclusion) if conclusion == "success" => {
                    Ok(Carry::Success(format!(
                        "velnor: the {} job of the newest real run of this commit succeeded: {url}\n",
                        self.check
                    )))
                }
                Verdict::Done(conclusion) => Err(CiError::new(format!(
                    "the {} job of the newest real run of this commit is {conclusion}: {url}",
                    self.check
                ))),
            };
        }
        Err(CiError::new(format!(
            "no real {} run of this commit for this pull request, head repository and base yet; push a commit or add the ci:run label again to start a real run",
            self.check
        )))
    }
}
