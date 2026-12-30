// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;

use crate::handoff::JobKey;

pub const KEY_STEP: &str = "velnor-key";
pub(crate) const MAX_TIMEOUT_MINUTES: u32 = 10_080;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    pub job: JobKey,
    pub job_name: String,
    pub timeout_minutes: u32,
    pub assets: Vec<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    job_key: String,
    job_name: String,
    timeout_minutes: u32,
    #[serde(default)]
    assets: Vec<usize>,
}

pub fn parse_recipients(json: &str, asset_count: usize) -> Result<Vec<Recipient>, String> {
    let raw: Vec<Raw> =
        serde_json::from_str(json).map_err(|e| format!("the recipients are not valid: {e}"))?;
    if raw.is_empty() {
        return Err("the recipients list is empty".to_owned());
    }
    let mut keys = BTreeSet::new();
    let mut names = BTreeSet::new();
    raw.into_iter()
        .map(|entry| {
            let job = JobKey::parse(&entry.job_key)?;
            if !keys.insert(job.clone()) {
                return Err(format!("job key {job} is listed twice"));
            }
            if !(1..=MAX_TIMEOUT_MINUTES).contains(&entry.timeout_minutes) {
                return Err(format!(
                    "timeout_minutes of {job} must be 1 to {MAX_TIMEOUT_MINUTES}"
                ));
            }
            if entry.job_name.is_empty() {
                return Err(format!("job_name of {job} is empty"));
            }
            if !names.insert(entry.job_name.clone()) {
                return Err(format!("job_name {:?} is listed twice", entry.job_name));
            }
            if let Some(index) = entry.assets.iter().find(|index| **index >= asset_count) {
                return Err(format!(
                    "{job} lists asset {index}, which --asset does not give"
                ));
            }
            Ok(Recipient {
                job,
                job_name: entry.job_name,
                timeout_minutes: entry.timeout_minutes,
                assets: entry.assets,
            })
        })
        .collect()
}

#[must_use]
pub fn encode_public(key: &[u8; 32]) -> String {
    URL_SAFE_NO_PAD.encode(key)
}

#[must_use]
pub fn decode_public(text: &str) -> Option<[u8; 32]> {
    let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
    <[u8; 32]>::try_from(bytes.as_slice())
        .ok()
        .filter(|_| text.len() == 43)
}

pub fn key_from_steps(names: &[&str]) -> Result<Option<[u8; 32]>, String> {
    let keyed: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| *name == KEY_STEP || name.starts_with(&format!("{KEY_STEP} ")))
        .collect();
    match keyed.as_slice() {
        [] => Ok(None),
        [only] => only
            .strip_prefix(KEY_STEP)
            .and_then(|rest| rest.strip_prefix(' '))
            .and_then(decode_public)
            .map(Some)
            .ok_or_else(|| format!("the step {only:?} does not carry a valid public key")),
        several => Err(format!("{} steps are named {KEY_STEP}", several.len())),
    }
}

#[cfg(test)]
#[path = "handoff_recipients_tests.rs"]
mod tests;
