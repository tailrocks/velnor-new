// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use crate::handoff_pace::{EAGER_WINDOW, paced_delay};
use std::fs::File;
use std::path::Path;

use serde::Deserialize;

use super::RunContext;
use crate::cli::SourcesBudgetArgs;
use crate::error::CiError;
use crate::escape::command_line;
use crate::handoff::{JobState, required_requests};
use crate::handoff_hold::hold_requests;
use crate::io::artifact_api::{ArtifactApi, Bound};
use crate::reports::Listed;
use crate::time::parse_utc;

const JOB_PAGE: usize = 100;
const JOB_PAGES: usize = 20;
pub(super) const COPY_LIMIT: u64 = crate::handoff::MAX_COPY_BYTES;

pub(super) const NO_CONCLUSION: &str = "no conclusion";

pub(super) fn started_before_attempt(
    started_at: Option<i64>,
    attempt_started: Option<i64>,
) -> bool {
    matches!(
        (started_at, attempt_started),
        (Some(started), Some(attempt)) if started < attempt
    )
}

#[derive(Debug)]
pub(super) struct RunApi {
    api: ArtifactApi,
    pub(super) ctx: RunContext,
}

#[derive(Deserialize)]
struct Jobs {
    jobs: Vec<Job>,
}

#[derive(Deserialize)]
struct Job {
    name: String,
    status: String,
    conclusion: Option<String>,
    started_at: Option<String>,
    #[serde(default)]
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    name: String,
    status: Option<String>,
    conclusion: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct JobEntry {
    pub(super) name: String,
    pub(super) state: JobState,
    pub(super) started_at: Option<i64>,
    pub(super) steps: Vec<String>,
}

#[derive(Deserialize)]
struct RateLimit {
    resources: Resources,
}

#[derive(Deserialize)]
struct Resources {
    core: Core,
}

#[derive(Deserialize)]
struct Core {
    remaining: u64,
}

#[derive(Deserialize)]
struct Attempt {
    run_started_at: Option<String>,
}

fn state_of(job: &Job) -> JobState {
    match job.status.as_str() {
        "completed" => JobState::Finished {
            conclusion: job
                .conclusion
                .clone()
                .unwrap_or_else(|| NO_CONCLUSION.to_owned()),
        },
        "in_progress" => job
            .started_at
            .as_deref()
            .and_then(parse_utc)
            .map_or(JobState::Queued, |started_at| JobState::Running {
                started_at,
            }),
        _ => JobState::Queued,
    }
}

impl RunApi {
    pub(super) fn from_env() -> Result<Self, CiError> {
        Self::bounded(Bound::SEALED)
    }

    pub(super) fn single_try_from_env() -> Result<Self, CiError> {
        Self::bounded(Bound::REUSE)
    }

    fn bounded(bound: Bound) -> Result<Self, CiError> {
        Ok(Self {
            api: ArtifactApi::new(crate::io::api_url(), crate::io::token()?, bound),
            ctx: RunContext::from_env()?,
        })
    }

    fn attempt_path(&self) -> String {
        format!(
            "/repos/{}/actions/runs/{}/attempts/{}",
            self.ctx.repo, self.ctx.run_id, self.ctx.attempt
        )
    }

    pub(super) fn attempt_started_at(&self) -> Result<Option<i64>, CiError> {
        let path = self.attempt_path();
        let parsed: Attempt = serde_json::from_slice(&self.api.json(&path)?)
            .map_err(|e| CiError::new(format!("GET {path}: not a run attempt: {e}")))?;
        Ok(parsed.run_started_at.as_deref().and_then(parse_utc))
    }

    pub(super) fn remaining_requests(&self) -> Result<u64, CiError> {
        remaining_requests(&self.api)
    }

    pub(super) fn poll_pause(&self, round: u32, since: Instant) -> Duration {
        let waited = since.elapsed();
        let remaining = (waited < EAGER_WINDOW)
            .then(|| self.remaining_requests().ok())
            .flatten();
        paced_delay(round, waited, remaining, super::jitter())
    }

    pub(super) fn artifacts(&self, name: Option<&str>) -> Result<Vec<Listed>, CiError> {
        self.api.list_named(&self.ctx.repo, self.ctx.run_id, name)
    }

    pub(super) fn jobs(&self) -> Result<Vec<JobEntry>, CiError> {
        let mut entries = Vec::new();
        for page in 1..=JOB_PAGES {
            let path = format!(
                "{}/jobs?per_page={JOB_PAGE}&page={page}",
                self.attempt_path()
            );
            let parsed: Jobs = serde_json::from_slice(&self.api.json(&path)?)
                .map_err(|e| CiError::new(format!("GET {path}: not a job listing: {e}")))?;
            let count = parsed.jobs.len();
            entries.extend(parsed.jobs.iter().map(|job| {
                JobEntry {
                    name: job.name.clone(),
                    state: state_of(job),
                    started_at: job.started_at.as_deref().and_then(parse_utc),
                    steps: job
                        .steps
                        .iter()
                        .filter(|step| {
                            step.status.as_deref() == Some("completed")
                                && step.conclusion.as_deref() == Some("success")
                        })
                        .map(|step| step.name.clone())
                        .collect(),
                }
            }));
            if count < JOB_PAGE {
                break;
            }
        }
        Ok(entries)
    }

    pub(super) fn download(&self, id: u64, scratch: &Path, limit: u64) -> Result<File, CiError> {
        self.api
            .download_limited(&self.ctx.repo, id, scratch, limit)
    }
}

fn remaining_requests(api: &ArtifactApi) -> Result<u64, CiError> {
    let limits: RateLimit = serde_json::from_slice(&api.json("/rate_limit")?)
        .map_err(|e| CiError::new(format!("GET /rate_limit: not a rate limit: {e}")))?;
    Ok(limits.resources.core.remaining)
}

pub(super) fn run_budget(args: &SourcesBudgetArgs) -> Result<String, CiError> {
    let api = ArtifactApi::new(crate::io::api_url(), crate::io::token()?, Bound::DEFAULT);
    let remaining = remaining_requests(&api)?;
    let recipients = super::recipients(&args.recipients_env, usize::MAX)?;
    let timeouts: Vec<u32> = recipients
        .iter()
        .map(|recipient| recipient.timeout_minutes)
        .collect();
    let needed = required_requests(&timeouts, args.queue_wait_minutes);
    if remaining < needed {
        return Err(CiError::new(format!(
            "the GitHub API budget is too low for the private-sources hand-off: {remaining} requests remain and {needed} are needed for {} recipients (2 requests for each poll that the minimum backoff allows in the longest wait, at most 60 minutes, plus one more listing, plus for each recipient as a consumer up to 34 jobs listings at 2 requests each while the producer has no runner, one run attempt request, one artifact listing per poll, a jobs listing on every 4th poll and the download, plus two run attempt requests for the producer's seal and hold); wait for the hourly reset or run fewer jobs",
            recipients.len()
        )));
    }
    let with_hold = needed + hold_requests(args.hold_minutes);
    if remaining < with_hold {
        return Ok(command_line(
            "warning",
            &format!(
                "{remaining} API requests remain: enough for the {needed} of the private-sources hand-off, but {with_hold} are needed with the later wait for the jobs that get a copy; if that wait runs out of requests and one of them fails, use Re-run all jobs"
            ),
        ));
    }
    Ok(format!(
        "{remaining} API requests remain; the hand-off needs at most {with_hold}\n"
    ))
}
