// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use super::api::{JobEntry, NO_CONCLUSION, RunApi, started_before_attempt};
use crate::cli::SourcesHoldArgs;
use crate::error::CiError;
use crate::escape::{command_line, stderr_line};
use crate::handoff::{JobState, PRIVATE_SOURCES_JOB};
use crate::handoff_hold::{Settled, hold_delay, hold_ends_in, hold_reserve, judge_recipient};
use crate::handoff_recipients::Recipient;
use crate::io::artifact_api::harness_scaled;

const NO_RECIPIENTS: &str = "[]";

fn settled(jobs: &[JobEntry], recipient: &Recipient, attempt_started: Option<i64>) -> Settled {
    let named: Vec<&JobEntry> = jobs
        .iter()
        .filter(|job| job.name == recipient.job_name)
        .collect();
    if !named.is_empty()
        && named
            .iter()
            .all(|job| started_before_attempt(job.started_at, attempt_started))
    {
        return Settled::Done;
    }
    let states: Vec<&JobState> = named
        .iter()
        .filter(|job| !started_before_attempt(job.started_at, attempt_started))
        .map(|job| &job.state)
        .collect();
    judge_recipient(&states)
}

fn drop_settled(
    pending: &mut Vec<Recipient>,
    unclear: &mut BTreeSet<String>,
    jobs: &[JobEntry],
    attempt_started: Option<i64>,
) -> Result<(), CiError> {
    let mut failed = Vec::new();
    pending.retain(
        |recipient| match settled(jobs, recipient, attempt_started) {
            Settled::NotYet => true,
            Settled::Done => false,
            Settled::Failed(conclusion)
                if conclusion == NO_CONCLUSION && unclear.insert(recipient.job_name.clone()) =>
            {
                true
            }
            Settled::Failed(conclusion) => {
                failed.push(format!("{} ended with {conclusion}", recipient.job_name));
                false
            }
        },
    );
    if failed.is_empty() {
        Ok(())
    } else {
        Err(CiError::new(format!(
            "{}; this job fails too, so that Re-run failed jobs runs it again and it seals to the new keys",
            failed.join("; ")
        )))
    }
}

fn job_age(jobs: &[JobEntry]) -> Option<Duration> {
    let started_at = jobs
        .iter()
        .find(|job| job.name == PRIVATE_SOURCES_JOB)?
        .started_at?;
    let seconds = u64::try_from(super::now_epoch() - started_at).ok()?;
    Some(Duration::from_secs(seconds))
}

fn limit_warning(pending: &[Recipient], waited: Duration) -> String {
    let names: Vec<&str> = pending
        .iter()
        .map(|recipient| recipient.job_name.as_str())
        .collect();
    let message = format!(
        "not finished after a wait of {} minutes: {}; if one of them fails, use Re-run all jobs",
        waited.as_secs() / 60,
        names.join(", ")
    );
    command_line("warning", &message)
}

pub(super) fn run(args: &SourcesHoldArgs) -> Result<String, CiError> {
    if super::required(&args.recipients_env)?.trim() == NO_RECIPIENTS {
        return Ok("No job to wait for\n".to_owned());
    }
    let mut pending = super::recipients(&args.recipients_env, usize::MAX)?;
    let timeouts: Vec<u32> = pending
        .iter()
        .map(|recipient| recipient.timeout_minutes)
        .collect();
    let reserve = hold_reserve(&timeouts, args.queue_wait_minutes);
    let api = RunApi::single_try_from_env()?;
    let attempt_started = if api.ctx.attempt > 1 {
        api.attempt_started_at().ok().flatten()
    } else {
        None
    };
    let started = Instant::now();
    let mut unclear = BTreeSet::new();
    let mut job_seen: Option<(Duration, Instant)> = None;
    loop {
        match api.jobs() {
            Ok(jobs) => {
                job_seen = job_seen.or_else(|| Some((job_age(&jobs)?, Instant::now())));
                drop_settled(&mut pending, &mut unclear, &jobs, attempt_started)?;
            }
            Err(why) => eprintln!(
                "{}",
                stderr_line(&format!("cannot list the jobs, trying again: {why}"))
            ),
        }
        if pending.is_empty() {
            return Ok("Every job that got a copy has ended without a failure\n".to_owned());
        }
        let left = hold_ends_in(
            args.minutes,
            args.until_job_minute,
            started.elapsed(),
            job_seen.map(|(age, seen)| age + seen.elapsed()),
        );
        if left.is_zero() {
            return Ok(limit_warning(&pending, started.elapsed()));
        }
        let delay = hold_delay(api.remaining_requests().ok(), reserve, super::jitter());
        std::thread::sleep(harness_scaled(delay).min(left));
    }
}
