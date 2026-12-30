// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;
use std::time::Duration;

pub const DOMAIN_TAG: &str = "velnor-private-sources-v1";
pub const PRIVATE_SOURCES_JOB: &str = velnor_model::PRIVATE_SOURCES_JOB_NAME;
pub const KEY_WAIT_MINUTES: u32 = 15;
pub const SEALED_FILE: &str = "sources.sealed";
pub const SIGNATURE_FILE: &str = "sources.sig";
pub const CARGO_TREES: [&str; 3] = ["git/db", "registry/index", "registry/cache"];
pub const REGISTRY_TREES: [&str; 2] = ["registry/index", "registry/cache"];
pub const PUBLIC_ARCHIVES: &str = "public-archives";
const CRATES_IO_SPARSE_PREFIX: &str = "index.crates.io-";
const CRATES_IO_GIT: [&str; 2] = ["github.com-1ecc6299db9ec823", "github.com-25cdd57fae9f0462"];

#[must_use]
pub fn public_registry(name: &str) -> bool {
    name.starts_with(CRATES_IO_SPARSE_PREFIX) || CRATES_IO_GIT.contains(&name)
}

const BASE_DELAY_SECONDS: u64 = 5;
const CEILING_SECONDS: u64 = 60;
const MIN_JITTER: f64 = 0.75;
const FIRST_QUEUED_POLL: Duration = Duration::from_secs(5);
const MAX_QUEUED_POLL: Duration = Duration::from_mins(2);
const QUEUED_JITTER: f64 = 0.2;
pub(crate) const BUDGET_WINDOW_MINUTES: u64 = 60;
pub(crate) const REQUESTS_PER_POLL: u64 = 2;
pub const PRODUCER_CHECK_EVERY: u32 = 4;
const DOWNLOAD_REQUESTS: u64 = 3;
const OPEN_ATTEMPT_REQUESTS: u64 = 1;
const ATTEMPT_REQUESTS: u64 = 2;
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
pub fn queued_poll_delay(look: u32, jitter: f64) -> Duration {
    let delay = FIRST_QUEUED_POLL
        .saturating_mul(2_u32.saturating_pow(look))
        .min(MAX_QUEUED_POLL);
    delay.mul_f64(1.0 + QUEUED_JITTER * jitter.clamp(0.0, 1.0))
}

#[must_use]
pub fn copy_wait_left(producer_started_at: i64, now: i64) -> Duration {
    let running = u64::try_from(now - producer_started_at).unwrap_or(0);
    Duration::from_secs(u64::from(KEY_WAIT_MINUTES) * 60)
        .saturating_sub(Duration::from_secs(running))
}

#[must_use]
pub fn required_requests(timeouts: &[u32], queue_minimum: u32) -> u64 {
    let longest = timeouts
        .iter()
        .map(|minutes| {
            u64::from(
                (*minutes)
                    .max(queue_minimum)
                    .saturating_add(KEY_WAIT_MINUTES),
            )
        })
        .max()
        .unwrap_or(0)
        .min(BUDGET_WINDOW_MINUTES);
    REQUESTS_PER_POLL * (polls_within(longest * 60) + 1)
        + consumer_requests() * timeouts.len() as u64
        + ATTEMPT_REQUESTS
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
    polls
        + checks
        + DOWNLOAD_REQUESTS
        + OPEN_ATTEMPT_REQUESTS
        + REQUESTS_PER_POLL * queued_listings_within(BUDGET_WINDOW_MINUTES * 60)
}

fn queued_listings_within(seconds: u64) -> u64 {
    let end = Duration::from_secs(seconds);
    let mut waited = Duration::ZERO;
    let mut listings = 1;
    let mut look = 0_u32;
    loop {
        let delay = queued_poll_delay(look, 0.0);
        if waited.saturating_add(delay) >= end {
            return listings;
        }
        waited += delay;
        listings += 1;
        look = look.saturating_add(1);
    }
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
pub fn judge_consumer(
    state: &JobState,
    timeout_minutes: u32,
    waited_seconds: i64,
    now: i64,
    queue_minimum: u32,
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
            if waited_seconds >= i64::from(timeout_minutes.max(queue_minimum)) * 60 =>
        {
            Wait::Lost(format!(
                "the job had no runner after {} minutes",
                timeout_minutes.max(queue_minimum)
            ))
        }
        _ => Wait::Keep,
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
        (["registry", "index" | "cache"], EntryKind::Directory)
        | (["git", "db", _, ..] | ["registry", "index" | "cache", _, ..], _)
        | ([PUBLIC_ARCHIVES], EntryKind::File { .. }) => Ok(Target::Cargo(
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
