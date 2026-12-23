// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cmp::Reverse;

use serde::Deserialize;

use crate::error::CiError;
use crate::github::ApiPage;
use crate::job_pages::Listed;
use crate::verdict::JobEvidence;
use crate::verdict_pull::{Linked, PullIdentity, Repository, null_as_empty};

#[derive(Debug, Deserialize)]
pub(crate) struct PullRun {
    pub(crate) id: u64,
    pub(crate) status: String,
    pub(crate) conclusion: Option<String>,
    pub(crate) event: String,
    pub(crate) head_sha: String,
    pub(crate) run_attempt: u32,
    pub(crate) run_started_at: Option<String>,
    pub(crate) html_url: Option<String>,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub(crate) pull_requests: Vec<Linked>,
    pub(crate) head_repository: Option<Repository>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    Stands,
    Stale,
    Unlisted,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RunJob {
    id: u64,
    name: String,
    run_attempt: u32,
    conclusion: Option<String>,
    #[serde(default)]
    steps: Vec<RunStep>,
}

impl Listed for RunJob {
    fn id(&self) -> u64 {
        self.id
    }
}

#[derive(Debug, Deserialize)]
struct RunStep {
    name: String,
    status: Option<String>,
    conclusion: Option<String>,
}

impl RunJob {
    pub(crate) fn evidence(self) -> JobEvidence {
        JobEvidence {
            name: self.name,
            attempt: self.run_attempt,
            conclusion: self.conclusion,
            steps: self.steps.into_iter().map(RunStep::evidence).collect(),
        }
    }
}

impl RunStep {
    fn evidence(self) -> (String, Option<String>) {
        let running = self.conclusion.is_none() && self.status.as_deref() == Some("in_progress");
        let conclusion = if running {
            Some("in_progress".to_owned())
        } else {
            self.conclusion
        };
        (self.name, conclusion)
    }
}

impl PullRun {
    pub(crate) fn tests(&self, head: &str) -> bool {
        self.event == "pull_request" && self.head_sha.eq_ignore_ascii_case(head)
    }

    pub(crate) fn finished(&self) -> bool {
        self.status == "completed" && self.run_started_at.is_some()
    }

    pub(crate) fn surely_newer_than(&self, other: &Self) -> bool {
        self.id > other.id
            && (other.run_attempt == 1
                || match (&self.run_started_at, &other.run_started_at) {
                    (None, started) => started.is_some(),
                    (Some(_), None) => false,
                    (Some(own), Some(started)) => own > started,
                })
    }

    pub(crate) fn lists_its_attempt(&self, jobs: &[JobEvidence]) -> bool {
        jobs.iter().any(|job| job.attempt >= self.run_attempt)
    }

    pub(crate) fn standing(&self, jobs: &[JobEvidence], required: &JobEvidence) -> Standing {
        if required.attempt == self.run_attempt {
            return Standing::Stands;
        }
        if !self.lists_its_attempt(jobs) {
            return Standing::Unlisted;
        }
        let ended = matches!(self.conclusion.as_deref(), Some("success" | "failure"));
        let passed = jobs
            .iter()
            .filter(|job| job.attempt == self.run_attempt)
            .all(|job| matches!(job.conclusion.as_deref(), Some("success" | "skipped")));
        if ended && passed {
            Standing::Stands
        } else {
            Standing::Stale
        }
    }

    pub(crate) fn same_attempt(&self, jobs: &[JobEvidence]) -> Result<(), CiError> {
        match jobs.iter().find(|job| job.attempt != self.run_attempt) {
            Some(job) => Err(CiError::new(format!(
                "run {} lists the job {} of attempt {} under its attempt {}, so its jobs cannot be told apart from another attempt's",
                self.id, job.name, job.attempt, self.run_attempt
            ))),
            None => Ok(()),
        }
    }
}

fn utc_time(text: &str) -> bool {
    text.len() == 20
        && text.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            10 => byte == b'T',
            13 | 16 => byte == b':',
            19 => byte == b'Z',
            _ => byte.is_ascii_digit(),
        })
}

pub(crate) const REAL_RUN_ADVICE: &str = "push a commit, close and reopen the pull request, or add the ci:run label again under pr_ci = \"label\", for a real run";

pub(crate) fn check_start_times(runs: &[&PullRun]) -> Result<(), CiError> {
    runs.iter()
        .find(|run| {
            run.run_started_at
                .as_deref()
                .is_some_and(|at| !utc_time(at))
        })
        .map_or(Ok(()), |run| {
            Err(CiError::new(format!(
                "run {} has a start time that is not a UTC time, so the newest run cannot be told",
                run.id
            )))
        })
}

pub(crate) fn newest_first<'a>(
    page: &'a ApiPage<PullRun>,
    head: &str,
    pull: &PullIdentity,
) -> Result<Vec<&'a PullRun>, CiError> {
    if page.total_count > page.items.len() {
        return Err(CiError::new(format!(
            "this commit has {} runs of this workflow and one page lists {}, so the newest real run cannot be told; push a new commit",
            page.total_count,
            page.items.len()
        )));
    }
    let mut runs: Vec<&PullRun> = page
        .items
        .iter()
        .filter(|run| {
            run.tests(head) && !pull.is_foreign(&run.pull_requests, run.head_repository.as_ref())
        })
        .collect();
    if let Some(run) = runs.iter().find(|run| run.run_attempt != 1) {
        return Err(CiError::new(format!(
            "run {} of this commit is a re-run (attempt {}), so no verdict is taken from this commit's runs; {REAL_RUN_ADVICE}: {}",
            run.id,
            run.run_attempt,
            run.html_url.as_deref().unwrap_or_default()
        )));
    }
    check_start_times(&runs)?;
    runs.sort_by_key(|run| {
        Reverse((
            run.run_started_at.is_none(),
            run.run_started_at.clone(),
            run.id,
        ))
    });
    if let Some(pair) = runs
        .windows(2)
        .find(|pair| pair[0].run_started_at == pair[1].run_started_at)
    {
        return Err(CiError::new(format!(
            "runs {} and {} of this pull request started at the same time, so the newest cannot be told; {REAL_RUN_ADVICE}",
            pair[0].id, pair[1].id
        )));
    }
    Ok(runs)
}
