// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use serde::Deserialize;
use velnor_model::{CARRY_VERDICT_STEP, DRAFT_GUARD_STEP};

use crate::error::CiError;
use crate::github::{ApiPage, GitHub, Repo, encode, parse, run_jobs_path};
use crate::merge_group::commit;
use crate::verdict::JobEvidence;
use crate::verdict_gather::pull_request_runs_path;
use crate::verdict_pull::PullIdentity;
use crate::verdict_runs::{
    PullRun, REAL_RUN_ADVICE, Reruns, RunJob, RunJobs, listing_complete, newest_first,
};

pub const MAX_CARRIED_RUNS: usize = 30;

#[derive(Deserialize)]
struct BaseTip {
    object: BaseObject,
}

#[derive(Deserialize)]
struct BaseObject {
    sha: String,
}

fn base_tip_path(repo: &Repo, base_ref: &str) -> String {
    let segments: Vec<String> = base_ref.split('/').map(encode).collect();
    format!("/repos/{repo}/git/ref/heads/{}", segments.join("/"))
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
pub(crate) fn carried_run(run: &PullRun, jobs: &[JobEvidence], required: &str) -> bool {
    let Some(job) = jobs.iter().find(|job| job.name == required) else {
        return false;
    };
    let shaped = carry_shaped(jobs, required);
    let step_ran = job.steps.iter().any(|(name, conclusion)| {
        name == CARRY_VERDICT_STEP
            && conclusion
                .as_deref()
                .is_some_and(|text| text != "skipped" && (text != "cancelled" || shaped))
    });
    let draft_gate = run.status == "completed"
        && job.conclusion.as_deref() == Some("failure")
        && job.steps.iter().any(|(name, conclusion)| {
            name == DRAFT_GUARD_STEP && conclusion.as_deref() == Some("failure")
        });
    step_ran || (draft_gate && shaped)
}

fn carry_shaped(jobs: &[JobEvidence], required: &str) -> bool {
    let mut others = jobs
        .iter()
        .filter(|other| other.name != required)
        .peekable();
    others.peek().is_some() && others.all(|other| other.conclusion.as_deref() == Some("skipped"))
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

    fn kind(&mut self, run: &PullRun) -> Result<Kind, CiError> {
        if let Some(kind) = self.classified.get(&run.id) {
            return Ok(kind.clone());
        }
        let body = self.github.get(&run_jobs_path(&self.repo, run.id, 1))?;
        let listed: RunJobs = parse(&body, "run jobs")?;
        listing_complete(run.id, listed.total_count, listed.jobs.len())?;
        let jobs: Vec<JobEvidence> = listed.jobs.into_iter().map(RunJob::evidence).collect();
        run.required_attempt(&jobs, &self.check)?;
        if jobs.iter().filter(|job| job.name == self.check).count() > 1 {
            return Err(CiError::new(format!(
                "run {} has more than one job named {}, so its verdict cannot be told",
                run.id, self.check
            )));
        }
        let kind = if carried_run(run, &jobs, &self.check) {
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
        if run.status == "completed" {
            self.classified.insert(run.id, kind.clone());
        }
        Ok(kind)
    }

    fn on_live_base(&self) -> Result<PullIdentity, CiError> {
        let body = self
            .github
            .get(&base_tip_path(&self.repo, self.pull.base_ref()))?;
        let tip: BaseTip = parse(&body, "base branch")?;
        if !commit(&tip.object.sha) {
            return Err(CiError::new(
                "the tip of the base branch is not a commit sha, so no verdict is carried",
            ));
        }
        Ok(self.pull.on_base(&tip.object.sha))
    }

    fn sole_real(&mut self, older: &[&PullRun]) -> Result<(), CiError> {
        for run in older {
            if matches!(self.kind(run)?, Kind::Real(_)) {
                return Err(CiError::new(format!(
                    "run {} of this commit is a re-run and another real run of this commit exists, so the newest cannot be told; {REAL_RUN_ADVICE}: {}",
                    run.id,
                    run.html_url.as_deref().unwrap_or_default()
                )));
            }
        }
        Ok(())
    }

    pub fn step(&mut self) -> Result<Carry, CiError> {
        let body = self
            .github
            .get(&pull_request_runs_path(&self.repo, &self.file, &self.head))?;
        let page: ApiPage<PullRun> = parse(&body, "workflow runs")?;
        let pull = self.on_live_base()?;
        let runs = newest_first(&page, &self.head, Some(self.own), &pull, Reruns::Allow)?;
        let reran = runs.iter().any(|run| run.run_attempt != 1);
        let mut skipped = 0;
        for (at, &run) in runs.iter().enumerate() {
            let url = run.html_url.clone().unwrap_or_else(|| run.id.to_string());
            if !pull.owns(&run.pull_requests, run.head_repository.as_ref()) {
                return Err(CiError::new(format!(
                    "a run of this commit does not list this pull request, head repository and the current tip of its base branch as its single pull request, so its class cannot be told and no verdict is carried; {REAL_RUN_ADVICE}: {url}"
                )));
            }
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
            if reran {
                self.sole_real(&runs[at + 1..])?;
            }
            if run.status != "completed" || run.run_started_at.is_none() {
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
                Verdict::Done(conclusion) if conclusion == "cancelled" => {
                    Err(CiError::new(format!(
                        "the {} job of the newest real run of this commit was cancelled, so no verdict is carried; re-run it: {url}",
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
            "no real {} run of this commit for this pull request, head repository and the current tip of its base branch yet; {REAL_RUN_ADVICE}",
            self.check
        )))
    }
}
