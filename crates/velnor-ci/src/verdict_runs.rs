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
    pub(crate) event: String,
    pub(crate) head_sha: String,
    pub(crate) run_attempt: u32,
    pub(crate) run_started_at: Option<String>,
    pub(crate) html_url: Option<String>,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub(crate) pull_requests: Vec<Linked>,
    pub(crate) head_repository: Option<Repository>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RunJobs {
    pub(crate) total_count: usize,
    pub(crate) jobs: Vec<RunJob>,
}

pub(crate) fn listing_complete(run: u64, total: usize, shown: usize) -> Result<(), CiError> {
    if shown < total {
        return Err(CiError::new(format!(
            "run {run} has {total} jobs and the listing shows {shown}, so the required job cannot be told apart"
        )));
    }
    Ok(())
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

pub(crate) fn newest_first<'a>(
    page: &'a ApiPage<PullRun>,
    head: &str,
    except: Option<u64>,
    pull: &PullIdentity,
) -> Result<Vec<&'a PullRun>, CiError> {
    if page.total_count > page.items.len() {
        return Err(CiError::new(format!(
            "this commit has {} runs of this workflow and one page lists {}, so the newest real run cannot be told; push a new commit",
            page.total_count,
            page.items.len()
        )));
    }
    let mut listed: Vec<&PullRun> = page
        .items
        .iter()
        .filter(|run| {
            run.event == "pull_request"
                && run.head_sha.eq_ignore_ascii_case(head)
                && Some(run.id) != except
                && !pull.is_foreign(&run.pull_requests, run.head_repository.as_ref())
        })
        .collect();
    if let Some(run) = listed.iter().find(|run| run.run_attempt != 1) {
        return Err(CiError::new(format!(
            "run {} of this commit is a re-run (attempt {}), so no verdict is taken from this commit's runs; push a commit or add the ci:run label again for a real run: {}",
            run.id,
            run.run_attempt,
            run.html_url.as_deref().unwrap_or_default()
        )));
    }
    if let Some(run) = listed.iter().find(|run| {
        run.run_started_at
            .as_deref()
            .is_some_and(|at| !utc_time(at))
    }) {
        return Err(CiError::new(format!(
            "run {} has a start time that is not a UTC time, so the newest run cannot be told",
            run.id
        )));
    }
    listed.sort_by_key(|run| Reverse((run.run_started_at.is_none(), run.run_started_at.clone())));
    if let Some(pair) = listed
        .windows(2)
        .find(|pair| pair[0].run_started_at == pair[1].run_started_at)
    {
        return Err(CiError::new(format!(
            "runs {} and {} of this pull request started at the same time, so the newest cannot be told; push a commit or add the ci:run label again for a real run",
            pair[0].id, pair[1].id
        )));
    }
    Ok(listed)
}
