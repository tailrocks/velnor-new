// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;
use std::time::Duration;

pub const DOMAIN_TAG: &str = "velnor-private-sources-v1";
pub const PRIVATE_SOURCES_JOB: &str = velnor_model::PRIVATE_SOURCES_JOB_NAME;
pub const KEY_WAIT_MINUTES: u32 = 15;
pub const QUEUE_WAIT_MINUTES: u32 = 120;
pub const SEALED_FILE: &str = "sources.sealed";
pub const SIGNATURE_FILE: &str = "sources.sig";
pub const CARGO_TREES: [&str; 3] = ["git/db", "registry/index", "registry/cache"];

const BASE_DELAY_SECONDS: u64 = 5;
const CEILING_SECONDS: u64 = 60;
const MIN_JITTER: f64 = 0.75;
const BUDGET_WINDOW_MINUTES: u64 = 60;
const REQUESTS_PER_POLL: u64 = 2;
pub const PRODUCER_CHECK_EVERY: u32 = 4;
const DOWNLOAD_REQUESTS: u64 = 3;
const HOLD_FAST_SECONDS: u64 = 15;
const HOLD_USUAL_SECONDS: u64 = 60;
const HOLD_SLOW_SECONDS: u64 = 300;
const HOLD_FAST_ABOVE: u64 = 700;
const HOLD_SLOW_BELOW: u64 = 400;
const HOLD_JITTER_SECONDS: f64 = 5.0;
const NAME_LIMIT: usize = 200;
pub(crate) const MAX_BLOB_BYTES: u64 = 5000 << 20;
pub const MAX_COPY_BYTES: u64 = MAX_BLOB_BYTES + (64 << 20);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct JobKey(String);

impl JobKey {
    pub fn parse(text: &str) -> Result<Self, String> {
        let plain = !text.is_empty()
            && text.len() <= NAME_LIMIT
            && !text.starts_with('.')
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
        if plain {
            Ok(Self(text.to_owned()))
        } else {
            Err(format!(
                "job key {text:?} must be 1 to {NAME_LIMIT} letters, digits, `-`, `_` or `.`"
            ))
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn sources_artifact(&self, attempt: u32) -> String {
        format!("velnor-sources-{}-{attempt}", self.0)
    }
}

impl fmt::Display for JobKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicKeyBytes(pub [u8; 32]);

impl PublicKeyBytes {
    pub fn parse(text: &str) -> Result<Self, String> {
        decode_hex::<32>(text)
            .map(Self)
            .ok_or_else(|| "a public key is 64 hexadecimal characters".to_owned())
    }
}

#[must_use]
pub fn decode_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.trim();
    if text.len() != N * 2 || !text.is_ascii() {
        return None;
    }
    let mut out = [0_u8; N];
    for (byte, pair) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}

#[must_use]
pub fn signing_message(
    job: &JobKey,
    run_id: u64,
    attempt: u32,
    ciphertext_sha256: &[u8; 32],
) -> Vec<u8> {
    let mut message = Vec::new();
    for field in [
        DOMAIN_TAG.as_bytes(),
        job.as_str().as_bytes(),
        run_id.to_string().as_bytes(),
        attempt.to_string().as_bytes(),
        ciphertext_sha256,
    ] {
        let length = u32::try_from(field.len()).unwrap_or(u32::MAX);
        message.extend_from_slice(&length.to_be_bytes());
        message.extend_from_slice(field);
    }
    message
}

#[must_use]
pub fn poll_delay(round: u32, jitter: f64) -> Duration {
    let base = BASE_DELAY_SECONDS
        .saturating_mul(1_u64.checked_shl(round).unwrap_or(u64::MAX))
        .min(CEILING_SECONDS);
    let factor = MIN_JITTER + (1.0 - MIN_JITTER) * jitter.clamp(0.0, 1.0);
    Duration::from_secs(base).mul_f64(factor)
}

#[must_use]
pub fn hold_delay(remaining_requests: Option<u64>, jitter: f64) -> Duration {
    let seconds = match remaining_requests {
        Some(remaining) if remaining > HOLD_FAST_ABOVE => HOLD_FAST_SECONDS,
        Some(remaining) if remaining < HOLD_SLOW_BELOW => HOLD_SLOW_SECONDS,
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
    let of_job = job_age.map_or(Duration::ZERO, |age| {
        Duration::from_secs(u64::from(until_job_minute) * 60).saturating_sub(age)
    });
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

#[must_use]
pub fn required_requests(timeouts: &[u32]) -> u64 {
    let longest = timeouts
        .iter()
        .map(|minutes| u64::from(minutes + KEY_WAIT_MINUTES))
        .max()
        .unwrap_or(0)
        .min(BUDGET_WINDOW_MINUTES);
    REQUESTS_PER_POLL * (polls_within(longest * 60) + 1)
        + consumer_requests() * timeouts.len() as u64
}

#[must_use]
pub fn producer_due(round: u32) -> bool {
    round.is_multiple_of(PRODUCER_CHECK_EVERY)
}

#[must_use]
pub fn consumer_requests() -> u64 {
    let polls = polls_within(u64::from(KEY_WAIT_MINUTES) * 60);
    let checks = (0..polls)
        .filter(|round| producer_due(u32::try_from(*round).unwrap_or(0)))
        .count() as u64;
    polls + checks + DOWNLOAD_REQUESTS
}

fn polls_within(seconds: u64) -> u64 {
    let (mut elapsed, mut polls, mut round) = (Duration::ZERO, 1, 0);
    loop {
        elapsed += poll_delay(round, 0.0);
        if elapsed > Duration::from_secs(seconds) {
            return polls;
        }
        polls += 1;
        round += 1;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobState {
    Queued,
    Running { started_at: i64 },
    Finished { conclusion: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wait {
    Keep,
    Lost(String),
}

#[must_use]
pub fn queue_wait_minutes(timeout_minutes: u32) -> u32 {
    timeout_minutes.max(QUEUE_WAIT_MINUTES)
}

#[must_use]
pub fn judge_consumer(
    state: &JobState,
    timeout_minutes: u32,
    waited_seconds: i64,
    now: i64,
) -> Wait {
    match state {
        JobState::Finished { conclusion } => Wait::Lost(format!(
            "the job ended with {conclusion} before it published a public key"
        )),
        JobState::Running { started_at }
            if now - started_at >= i64::from(KEY_WAIT_MINUTES) * 60 =>
        {
            Wait::Lost(format!(
                "no public key {KEY_WAIT_MINUTES} minutes after the job started"
            ))
        }
        JobState::Queued
            if waited_seconds >= i64::from(queue_wait_minutes(timeout_minutes)) * 60 =>
        {
            Wait::Lost(format!(
                "the job had no runner after {} minutes",
                queue_wait_minutes(timeout_minutes)
            ))
        }
        _ => Wait::Keep,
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

#[must_use]
pub fn producer_ended(state: &JobState, attempt: u32) -> Option<String> {
    let JobState::Finished { conclusion } = state else {
        return None;
    };
    let ended =
        format!("{PRIVATE_SOURCES_JOB} ended with {conclusion} and sealed no copy for this job");
    Some(if attempt > 1 && conclusion == "success" {
        format!(
            "{ended} in attempt {attempt}. A copy is sealed for one attempt only, and 'Re-run failed jobs' does not run {PRIVATE_SOURCES_JOB} again after it passed: re-run all jobs"
        )
    } else {
        ended
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File { executable: bool },
    Directory,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Cargo(Vec<String>),
    Asset(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    NotText,
    Empty,
    Absolute,
    BadPart(String),
    Link,
    Outside(String),
    UnknownAsset(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotText => f.write_str("an entry name that is not UTF-8"),
            Self::Empty => f.write_str("an entry with an empty name"),
            Self::Absolute => f.write_str("an absolute path"),
            Self::BadPart(part) => write!(f, "a path part {part:?}"),
            Self::Link => f.write_str(
                "a link, device file or other entry that is not a regular file or directory",
            ),
            Self::Outside(path) => write!(
                f,
                "{path:?}, outside git/db/, registry/index/, registry/cache/ and assets/<index>/"
            ),
            Self::UnknownAsset(path) => write!(f, "{path:?}, which no --asset names"),
        }
    }
}

pub fn classify(path: &[u8], kind: EntryKind, assets: &[&str]) -> Result<Target, Refusal> {
    let text = std::str::from_utf8(path).map_err(|_| Refusal::NotText)?;
    if text.is_empty() {
        return Err(Refusal::Empty);
    }
    if text.starts_with('/') {
        return Err(Refusal::Absolute);
    }
    if kind == EntryKind::Other {
        return Err(Refusal::Link);
    }
    let trimmed = if kind == EntryKind::Directory {
        text.strip_suffix('/').unwrap_or(text)
    } else {
        text
    };
    let parts: Vec<&str> = trimmed.split('/').collect();
    if let Some(bad) = parts
        .iter()
        .find(|part| part.is_empty() || **part == "." || **part == ".." || part.contains('\0'))
    {
        return Err(Refusal::BadPart((*bad).to_owned()));
    }
    match (parts.as_slice(), kind) {
        (["git", "db", _, ..] | ["registry", "index" | "cache", _, ..], _) => Ok(Target::Cargo(
            parts.iter().map(|part| (*part).to_owned()).collect(),
        )),
        (["assets", index, name], EntryKind::File { .. }) => {
            let index: usize = index
                .parse()
                .ok()
                .filter(|index| *index < assets.len())
                .ok_or_else(|| Refusal::UnknownAsset(text.to_owned()))?;
            if assets.get(index) == Some(name) {
                Ok(Target::Asset(index))
            } else {
                Err(Refusal::UnknownAsset(text.to_owned()))
            }
        }
        _ => Err(Refusal::Outside(text.to_owned())),
    }
}

#[must_use]
pub fn blob_refusal(size: u64) -> Option<String> {
    (size > MAX_BLOB_BYTES).then(|| {
        format!(
            "the sealed copy is {size} bytes, over the {MAX_BLOB_BYTES} bytes that one blob upload takes; fetch fewer or smaller private release assets"
        )
    })
}

#[must_use]
pub fn rfc3339_utc(epoch: i64) -> String {
    let days = epoch.div_euclid(86_400);
    let seconds = epoch.rem_euclid(86_400);
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds / 3_600,
        seconds % 3_600 / 60,
        seconds % 60
    )
}

#[cfg(test)]
#[path = "handoff_tests.rs"]
mod tests;
