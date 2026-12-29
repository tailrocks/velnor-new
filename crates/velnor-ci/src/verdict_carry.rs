// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use velnor_model::helper_gates::VERDICT_RECORD_HELPER;
use velnor_model::{RecordKind, VerdictRecord};

use crate::error::CiError;
use crate::github::{ApiPage, GitHub, Repo, parse, run_jobs_path};
use crate::job_pages::{JobPages, list_jobs};
use crate::verdict::JobEvidence;
use crate::verdict_gather::pull_request_runs_path;
use crate::verdict_runs::{PullRun, REAL_RUN_ADVICE, RunJob, check_start_times};
use crate::verdict_target::{CarryTarget, HeadRepository};

pub const DEFAULT_POLL_SECONDS: u64 = 15;
pub const DEFAULT_MAX_POLLS: u64 = 21;
pub const DEFAULT_MAX_SECONDS: u64 = 1200;
pub const MAX_REQUESTS: u32 = 200;

const RUN_PAGES: u32 = 10;

#[derive(Debug, Clone)]
enum Verdict {
    Unfinished,
    LaterAttempt,
    Unrecorded,
    Behind(&'static str),
    Renamed { conclusion: String },
    Done(String),
}

#[derive(Debug, Clone)]
enum Kind {
    Ignored,
    Real(Verdict),
}

impl Kind {
    fn is_awaited(&self) -> bool {
        matches!(
            self,
            Self::Real(Verdict::Unfinished | Verdict::LaterAttempt)
        )
    }

    fn is_settled(&self) -> bool {
        match self {
            Self::Real(Verdict::Done(conclusion)) => conclusion != "cancelled",
            Self::Real(Verdict::Unrecorded | Verdict::Renamed { .. }) => true,
            Self::Ignored | Self::Real(_) => false,
        }
    }
}

fn renamed_required(job: &JobEvidence, check: &str) -> bool {
    let quoted = check.replace('\'', "''");
    let suffix = format!(" && '{quoted}' || '{quoted} (ignored event)' }}}}");
    job.name.starts_with("${{") && job.name.ends_with(&suffix)
}

#[derive(Debug)]
struct Reading {
    poll: u64,
    kind: Kind,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Carry {
    Success(String),
    Running(String),
    Unsettled(CiError),
}

fn tested_nothing(job: &JobEvidence, jobs: &[JobEvidence]) -> bool {
    let mut others = jobs
        .iter()
        .filter(|other| other.name != job.name)
        .peekable();
    jobs.iter().all(|job| job.attempt == 1)
        && job.steps.is_empty()
        && matches!(job.conclusion.as_deref(), None | Some("cancelled"))
        && others.peek().is_some()
        && others.all(|other| other.conclusion.as_deref() == Some("skipped"))
}

fn record_of(job: &JobEvidence) -> Option<VerdictRecord<'_>> {
    let mut records = job
        .steps
        .iter()
        .filter_map(|(name, _)| VerdictRecord::parse(name));
    records.next().filter(|_| records.next().is_none())
}

pub fn delays(initial: u64) -> impl Iterator<Item = u64> {
    (0_u32..).map(move |poll| initial.saturating_mul(1_u64 << poll.min(2)))
}

pub struct Carrier<'a> {
    github: &'a dyn GitHub,
    repo: Repo,
    file: String,
    head: String,
    target: CarryTarget,
    check: String,
    own: u64,
    passed_over: BTreeSet<u64>,
    readings: BTreeMap<(u64, u32), Reading>,
    poll: u64,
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
        target: CarryTarget,
        check: String,
        own: u64,
    ) -> Self {
        Self {
            github,
            repo,
            file,
            head,
            target,
            check,
            own,
            passed_over: BTreeSet::new(),
            readings: BTreeMap::new(),
            poll: 0,
        }
    }

    fn runs(&self) -> Result<Option<Vec<PullRun>>, CiError> {
        let path = pull_request_runs_path(&self.repo, &self.file, &self.head);
        let mut runs: Vec<PullRun> = Vec::new();
        let mut seen = BTreeSet::new();
        for page in 1..=RUN_PAGES {
            let body = self.github.get(&format!("{path}&page={page}"))?;
            let ApiPage { total_count, items } = parse::<ApiPage<PullRun>>(&body, "workflow runs")?;
            let empty = items.is_empty();
            runs.extend(items.into_iter().filter(|run| seen.insert(run.id)));
            if runs.len() == total_count {
                return Ok(Some(runs));
            }
            if empty || runs.len() > total_count {
                return Ok(None);
            }
        }
        Err(CiError::new(format!(
            "this commit has more runs of this workflow than the {RUN_PAGES} pages that are read, so the newest real run cannot be told; push a new commit"
        )))
    }

    fn verdict(&self, run: &PullRun, jobs: &[JobEvidence], recorded: bool) -> Verdict {
        if jobs.iter().any(|job| job.attempt > run.run_attempt) {
            return Verdict::LaterAttempt;
        }
        if !run.finished() {
            return Verdict::Unfinished;
        }
        let Some(job) = jobs.iter().find(|job| job.name == self.check) else {
            return Verdict::Behind("is not listed");
        };
        if job.attempt != run.run_attempt {
            return Verdict::Behind("is still listed with an older attempt");
        }
        let Some(conclusion) = &job.conclusion else {
            return Verdict::Behind("is listed without a conclusion");
        };
        if conclusion == "success" && !recorded {
            return Verdict::Unrecorded;
        }
        Verdict::Done(conclusion.clone())
    }

    fn kind(&mut self, run: &PullRun) -> Result<Kind, CiError> {
        let repository = self.target.head_repository(run.head_repository.as_ref());
        if repository == HeadRepository::Other || self.passed_over.contains(&run.id) {
            return Ok(Kind::Ignored);
        }
        let key = (run.id, run.run_attempt);
        if let Some(reading) = self.readings.get(&key)
            && (reading.poll == self.poll || !reading.kind.is_awaited())
        {
            return Ok(reading.kind.clone());
        }
        let jobs = list_jobs::<RunJob>(self.github, run.id, JobPages::Carry, |page| {
            run_jobs_path(&self.repo, run.id, page)
        })?;
        let jobs: Vec<JobEvidence> = jobs.into_iter().map(RunJob::evidence).collect();
        let mut required = jobs.iter().filter(|job| job.name == self.check);
        let job = required.next();
        if required.next().is_some() {
            return Err(CiError::new(format!(
                "run {} has more than one job named {}, so its verdict cannot be told",
                run.id, self.check
            )));
        }
        let renamed_job = if job.is_none() {
            let mut renamed = jobs.iter().filter(|job| renamed_required(job, &self.check));
            let found = renamed.next();
            if renamed.next().is_some() {
                return Err(CiError::new(format!(
                    "run {} has more than one job named like the required check {}, so its verdict cannot be told",
                    run.id, self.check
                )));
            }
            found
        } else {
            None
        };
        let record = job.and_then(record_of);
        let ignored = match record {
            Some(record) => record.kind == RecordKind::Carried || !self.target.owns(&record),
            None => {
                job.is_some_and(|job| {
                    job.attempt >= run.run_attempt
                        && (!run.finished() || job.conclusion.is_some())
                        && (tested_nothing(job, &jobs)
                            || run.finished() && job.conclusion.as_deref() == Some("skipped"))
                }) || renamed_job.is_some_and(|job| {
                    job.attempt >= run.run_attempt
                        && run.finished()
                        && job.conclusion.as_deref() == Some("skipped")
                })
            }
        };
        if ignored && record.is_some() {
            self.passed_over.insert(run.id);
            return Ok(Kind::Ignored);
        }
        let kind = if ignored {
            Kind::Ignored
        } else if let Some(renamed) =
            renamed_job.filter(|job| run.finished() && job.attempt >= run.run_attempt)
        {
            Kind::Real(Verdict::Renamed {
                conclusion: renamed
                    .conclusion
                    .clone()
                    .unwrap_or_else(|| "without a conclusion".to_owned()),
            })
        } else {
            let recorded = record.is_some() && repository == HeadRepository::Same;
            Kind::Real(self.verdict(run, &jobs, recorded))
        };
        let reading = Reading {
            poll: self.poll,
            kind: kind.clone(),
        };
        self.readings.insert(key, reading);
        Ok(kind)
    }

    fn deciding(&mut self, runs: &[&PullRun]) -> Result<Vec<(String, Verdict)>, CiError> {
        let mut newest: Vec<&PullRun> = Vec::new();
        let mut verdicts = Vec::new();
        for &run in runs {
            let Kind::Real(verdict) = self.kind(run)? else {
                continue;
            };
            let superseded = newest.iter().any(|newer| newer.surely_newer_than(run));
            if superseded && !matches!(verdict, Verdict::LaterAttempt) {
                continue;
            }
            let url = run.html_url.clone().unwrap_or_else(|| run.id.to_string());
            newest.push(run);
            verdicts.push((url, verdict));
        }
        Ok(verdicts)
    }

    pub fn step(&mut self) -> Result<Carry, CiError> {
        let Some(runs) = self.runs()? else {
            return Ok(Carry::Unsettled(CiError::new(
                "the listing of the runs of this commit changed while it was read, so the newest real run cannot be told",
            )));
        };
        let of_head: Vec<&PullRun> = runs.iter().filter(|run| run.tests(&self.head)).collect();
        if let Some(base) = of_head
            .iter()
            .find_map(|run| self.target.moved_to(&run.pull_requests))
        {
            return Ok(Carry::Unsettled(CiError::new(format!(
                "this pull request now goes into {base}, another base branch than the event of this run names, so no verdict is carried"
            ))));
        }
        let own = self.own;
        let mut others: Vec<&PullRun> = of_head.into_iter().filter(|run| run.id != own).collect();
        check_start_times(&others)?;
        others.sort_by_key(|run| Reverse(run.id));
        self.poll += 1;
        loop {
            let verdicts = self.deciding(&others)?;
            let carry = self.decide(&verdicts);
            let unsettled = match &carry {
                Ok(Carry::Running(_)) => return carry,
                Ok(Carry::Unsettled(_)) => true,
                Ok(Carry::Success(_)) | Err(_) => false,
            };
            let (poll, read) = (self.poll, self.readings.len());
            self.readings.retain(|_, reading| {
                reading.poll == poll || unsettled && reading.kind.is_settled()
            });
            if self.readings.len() == read {
                return carry;
            }
        }
    }

    fn decide(&self, verdicts: &[(String, Verdict)]) -> Result<Carry, CiError> {
        let Some((newest, _)) = verdicts.first() else {
            return Ok(Carry::Unsettled(CiError::new(format!(
                "no real {} run of this commit for this pull request and its base branch yet; {REAL_RUN_ADVICE}",
                self.check
            ))));
        };
        let mut refusals: Vec<_> = verdicts
            .iter()
            .filter_map(|(url, verdict)| self.refusal(url, verdict))
            .collect();
        refusals.sort_by_key(|refusal| match refusal {
            Err(_) => 0,
            Ok(Carry::Running(_)) => 1,
            Ok(_) => 2,
        });
        refusals.into_iter().next().unwrap_or_else(|| {
            Ok(Carry::Success(format!(
                "velnor: the {} job of the newest real run of this commit succeeded: {newest}\n",
                self.check
            )))
        })
    }

    fn refusal(&self, url: &str, verdict: &Verdict) -> Option<Result<Carry, CiError>> {
        let check = &self.check;
        let refused = match verdict {
            Verdict::Done(conclusion) if conclusion == "success" => return None,
            Verdict::Unfinished | Verdict::LaterAttempt => {
                return Some(Ok(Carry::Running(url.to_owned())));
            }
            Verdict::Done(conclusion) if conclusion == "cancelled" => {
                return Some(Ok(Carry::Unsettled(CiError::new(format!(
                    "the {check} job of the newest real run of this commit was cancelled, so no verdict is carried; re-run it: {url}"
                )))));
            }
            Verdict::Behind(listed) => {
                return Some(Ok(Carry::Unsettled(CiError::new(format!(
                    "the newest real run of this commit has ended, but its {check} job {listed}, so no verdict is carried; re-run all jobs: {url}"
                )))));
            }
            Verdict::Renamed { conclusion } => {
                return Some(Ok(Carry::Unsettled(CiError::new(format!(
                    "the newest real run of this commit lists its required job under an unevaluated name with conclusion {conclusion}, not under {check}, so no verdict is carried; push a new commit: {url}"
                )))));
            }
            Verdict::Done(conclusion) => {
                format!(
                    "the {check} job of the newest real run of this commit is {conclusion}: {url}"
                )
            }
            Verdict::Unrecorded => {
                let (major, minor, patch) = VERDICT_RECORD_HELPER.first();
                format!(
                    "a run of this commit does not record the pull request and the base branch that it tested, so no verdict is carried; {REAL_RUN_ADVICE}; if that run records nothing either, render the workflow again with velnor-gen {major}.{minor}.{patch} or later: {url}"
                )
            }
        };
        Some(Err(CiError::new(refused)))
    }
}
