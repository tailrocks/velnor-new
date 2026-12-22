// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use super::api::{JobEntry, NO_CONCLUSION, RunApi};
use crate::cli::SourcesHoldArgs;
use crate::error::CiError;
use crate::escape::{command_line, stderr_line};
use crate::handoff::{JobState, Settled, hold_delay, judge_recipient};
use crate::handoff_recipients::Recipient;
use crate::io::artifact_api::harness_divisor;

const NO_RECIPIENTS: &str = "[]";

fn settled(jobs: &[JobEntry], recipient: &Recipient) -> Settled {
    let states: Vec<&JobState> = jobs
        .iter()
        .filter(|job| job.name == recipient.job_name)
        .map(|job| &job.state)
        .collect();
    judge_recipient(&states)
}

fn list(api: &RunApi, pending: &[Recipient]) -> Result<Vec<JobEntry>, CiError> {
    let jobs = api.jobs()?;
    let unclear = pending.iter().any(|recipient| {
        matches!(settled(&jobs, recipient), Settled::Failed(conclusion) if conclusion == NO_CONCLUSION)
    });
    if unclear { api.jobs() } else { Ok(jobs) }
}

fn drop_settled(pending: &mut Vec<Recipient>, jobs: &[JobEntry]) -> Result<(), CiError> {
    let mut failed = Vec::new();
    pending.retain(|recipient| match settled(jobs, recipient) {
        Settled::NotYet => true,
        Settled::Done => false,
        Settled::Failed(conclusion) => {
            failed.push(format!("{} ended with {conclusion}", recipient.job_name));
            false
        }
    });
    if failed.is_empty() {
        Ok(())
    } else {
        Err(CiError::new(format!(
            "{}; this job fails too, so that Re-run failed jobs runs it again and it seals to the new keys",
            failed.join("; ")
        )))
    }
}

fn limit_warning(pending: &[Recipient], minutes: u32) -> String {
    let names: Vec<&str> = pending
        .iter()
        .map(|recipient| recipient.job_name.as_str())
        .collect();
    let message = format!(
        "not finished after {minutes} minutes: {}; if one of them fails, use Re-run all jobs",
        names.join(", ")
    );
    command_line("warning", &message)
}

pub(super) fn run(args: &SourcesHoldArgs) -> Result<String, CiError> {
    if super::required(&args.recipients_env)?.trim() == NO_RECIPIENTS {
        return Ok("No job to wait for\n".to_owned());
    }
    let mut pending = super::recipients(&args.recipients_env, usize::MAX)?;
    let api = RunApi::single_try_from_env()?;
    let started = Instant::now();
    let limit = Duration::from_secs(u64::from(args.minutes) * 60);
    loop {
        match list(&api, &pending) {
            Ok(jobs) => drop_settled(&mut pending, &jobs)?,
            Err(why) => eprintln!(
                "{}",
                stderr_line(&format!("cannot list the jobs, trying again: {why}"))
            ),
        }
        if pending.is_empty() {
            return Ok("Every job that got a copy has ended without a failure\n".to_owned());
        }
        let remaining = limit.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Ok(limit_warning(&pending, args.minutes));
        }
        std::thread::sleep((hold_delay(super::jitter()) / harness_divisor()).min(remaining));
    }
}
