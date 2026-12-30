// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use crate::handoff::{BUDGET_WINDOW_MINUTES, JobState, REQUESTS_PER_POLL, required_requests};

const HOLD_FAST_SECONDS: u64 = 15;
const HOLD_USUAL_SECONDS: u64 = 60;
const HOLD_SLOW_SECONDS: u64 = 300;
const HOLD_LEAST_RESERVE: u64 = 400;
const HOLD_MOST_RESERVE: u64 = 600;
const HOLD_RESERVE_MARGIN: u64 = 100;
const HOLD_FAST_MARGIN: u64 = 300;
const HOLD_JITTER_SECONDS: f64 = 5.0;
const HOLD_UNKNOWN_AGE_MINUTES: u64 = 4;

#[must_use]
pub fn hold_reserve(timeouts: &[u32], queue_minimum: u32) -> u64 {
    (required_requests(timeouts, queue_minimum) + HOLD_RESERVE_MARGIN)
        .clamp(HOLD_LEAST_RESERVE, HOLD_MOST_RESERVE)
}

#[must_use]
pub fn hold_delay(remaining_requests: Option<u64>, reserve: u64, jitter: f64) -> Duration {
    let seconds = match remaining_requests {
        Some(remaining) if remaining > reserve + HOLD_FAST_MARGIN => HOLD_FAST_SECONDS,
        Some(remaining) if remaining < reserve => HOLD_SLOW_SECONDS,
        _ => HOLD_USUAL_SECONDS,
    };
    Duration::from_secs(seconds)
        + Duration::from_secs_f64(HOLD_JITTER_SECONDS * jitter.clamp(0.0, 1.0))
}

#[must_use]
pub fn hold_ends_in(
    minutes: u32,
    until_job_minute: u32,
    waited: Duration,
    job_age: Option<Duration>,
) -> Duration {
    let own = Duration::from_secs(u64::from(minutes) * 60).saturating_sub(waited);
    let of_job = match job_age {
        _ if until_job_minute == 0 => Duration::ZERO,
        Some(age) => Duration::from_secs(u64::from(until_job_minute) * 60).saturating_sub(age),
        None => Duration::from_secs(HOLD_UNKNOWN_AGE_MINUTES * 60).saturating_sub(waited),
    };
    own.max(of_job)
}

#[must_use]
pub fn hold_requests(minutes: u32) -> u64 {
    if minutes == 0 {
        0
    } else {
        let seconds = u64::from(minutes).min(BUDGET_WINDOW_MINUTES) * 60;
        REQUESTS_PER_POLL * (seconds / HOLD_SLOW_SECONDS + 1)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    NotYet,
    Done,
    Failed(String),
}

#[must_use]
pub fn judge_recipient(states: &[&JobState]) -> Settled {
    let failed = states.iter().find_map(|state| match state {
        JobState::Finished { conclusion }
            if !matches!(conclusion.as_str(), "success" | "skipped" | "neutral") =>
        {
            Some(conclusion.clone())
        }
        _ => None,
    });
    let finished = |state: &&JobState| matches!(state, JobState::Finished { .. });
    match failed {
        Some(conclusion) => Settled::Failed(conclusion),
        None if !states.is_empty() && states.iter().all(finished) => Settled::Done,
        None => Settled::NotYet,
    }
}

#[cfg(test)]
#[path = "handoff_hold_tests.rs"]
mod tests;
