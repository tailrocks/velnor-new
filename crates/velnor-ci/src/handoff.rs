// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;
use std::time::Duration;

pub const DOMAIN_TAG: &str = "velnor-private-sources-v1";
pub const PRIVATE_SOURCES_JOB: &str = "private-sources";
pub const KEY_WAIT_MINUTES: u32 = 15;
pub const SEALED_FILE: &str = "sources.sealed";
pub const SIGNATURE_FILE: &str = "sources.sig";
pub const PUBLIC_KEY_FILE: &str = "public.key";

const BASE_DELAY_SECONDS: u64 = 5;
const CEILING_SECONDS: u64 = 60;
const MIN_JITTER: f64 = 0.75;
const MAX_TIMEOUT_MINUTES: u32 = 10_080;
const BUDGET_WINDOW_MINUTES: u64 = 60;
const REQUESTS_PER_POLL: u64 = 2;
const REQUESTS_PER_JOB: u64 = 18;
const NAME_LIMIT: usize = 200;
const MAX_BLOB_BYTES: u64 = 5000 << 20;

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
    pub fn key_artifact(&self, attempt: u32) -> String {
        format!("velnor-key-{}-{attempt}", self.0)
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expectation {
    pub job: JobKey,
    pub timeout_minutes: u32,
}

impl Expectation {
    pub fn parse(text: &str) -> Result<Self, String> {
        let (job, timeout) = text
            .split_once('=')
            .ok_or_else(|| format!("expected <job-key>=<timeout-minutes>, got {text:?}"))?;
        let timeout_minutes = timeout
            .parse::<u32>()
            .ok()
            .filter(|minutes| (1..=MAX_TIMEOUT_MINUTES).contains(minutes))
            .ok_or_else(|| {
                format!(
                    "timeout-minutes of {job} must be 1 to {MAX_TIMEOUT_MINUTES}, got {timeout:?}"
                )
            })?;
        Ok(Self {
            job: JobKey::parse(job)?,
            timeout_minutes,
        })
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
pub fn required_requests(expect: &[Expectation]) -> u64 {
    let longest = expect
        .iter()
        .map(|expectation| u64::from(expectation.timeout_minutes + KEY_WAIT_MINUTES))
        .max()
        .unwrap_or(0)
        .min(BUDGET_WINDOW_MINUTES);
    REQUESTS_PER_POLL * (polls_within(longest * 60) + 1) + REQUESTS_PER_JOB * expect.len() as u64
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
) -> Wait {
    match state {
        JobState::Finished { conclusion } => Wait::Lost(format!(
            "the job ended with {conclusion} before it uploaded a public key"
        )),
        JobState::Running { started_at }
            if now - started_at >= i64::from(KEY_WAIT_MINUTES) * 60 =>
        {
            Wait::Lost(format!(
                "no public key {KEY_WAIT_MINUTES} minutes after the job started"
            ))
        }
        JobState::Queued if waited_seconds >= i64::from(timeout_minutes) * 60 => Wait::Lost(
            format!("the job was still queued at its timeout-minutes of {timeout_minutes}"),
        ),
        _ => Wait::Keep,
    }
}

#[must_use]
pub fn producer_ended(state: &JobState) -> Option<String> {
    match state {
        JobState::Finished { conclusion } => Some(format!(
            "{PRIVATE_SOURCES_JOB} ended with {conclusion} and sealed no copy for this job"
        )),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File { executable: bool },
    Directory,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    GitDb(Vec<String>),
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
            Self::Outside(path) => write!(f, "{path:?}, outside git/db/ and assets/<index>/"),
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
        (["git", "db", rest @ ..], _) if !rest.is_empty() => Ok(Target::GitDb(
            rest.iter().map(|part| (*part).to_owned()).collect(),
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
mod tests {
    use super::*;

    fn job(text: &str) -> JobKey {
        JobKey::parse(text).unwrap_or_else(|e| unreachable!("{e}"))
    }

    #[test]
    fn no_two_field_tuples_encode_alike() {
        let digest = [7_u8; 32];
        let first = signing_message(&job("ab"), 1, 12, &digest);
        let second = signing_message(&job("a"), 11, 2, &digest);
        let third = signing_message(&job("ab"), 11, 2, &digest);
        assert_ne!(first, second);
        assert_ne!(first, third);
        assert_ne!(second, third);
    }

    #[test]
    fn a_long_deadline_cannot_price_a_run_out_of_the_hourly_budget() {
        let expect = [Expectation::parse("a=360").unwrap_or_else(|e| unreachable!("{e}"))];
        assert_eq!(required_requests(&expect), 2 * (83 + 1) + 18);
    }

    #[test]
    fn the_poll_delay_doubles_from_five_to_a_sixty_second_ceiling() {
        let seconds: Vec<u64> = (0..6)
            .map(|round| poll_delay(round, 1.0).as_secs())
            .collect();
        assert_eq!(seconds, [5, 10, 20, 40, 60, 60]);
        assert!(poll_delay(9, 0.0) >= Duration::from_secs(45));
    }

    #[test]
    fn a_copy_over_the_single_blob_limit_is_refused_with_its_size() {
        assert!(blob_refusal(5000 << 20).is_none());
        assert!(blob_refusal((5000 << 20) + 1).is_some_and(|text| text.contains("5242880001")));
    }

    #[test]
    fn a_date_formats_as_the_service_expects() {
        assert_eq!(rfc3339_utc(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(rfc3339_utc(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn only_git_db_and_declared_assets_are_entries() {
        let file = EntryKind::File { executable: false };
        let assets = ["tool.tar"];
        assert_eq!(
            classify(b"git/db/x-1/HEAD", file, &assets),
            Ok(Target::GitDb(vec!["x-1".into(), "HEAD".into()]))
        );
        assert_eq!(
            classify(b"assets/0/tool.tar", file, &assets),
            Ok(Target::Asset(0))
        );
        for bad in [
            &b"/git/db/x"[..],
            b"git/db/../x",
            b"git/db/./x",
            b"git/db//x",
            b"git/db",
            b"git/x",
            b"assets/1/tool.tar",
            b"assets/0/other",
            b"etc/passwd",
        ] {
            assert!(classify(bad, file, &assets).is_err(), "{bad:?}");
        }
        assert!(classify(b"git/db/x", EntryKind::Other, &assets).is_err());
    }
}
