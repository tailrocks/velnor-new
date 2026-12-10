// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cmp::Reverse;

use serde::Deserialize;

use crate::error::CiError;
use crate::github::ApiPage;
use crate::verdict_pull::{HeadRepository, Linked, null_as_empty};

#[derive(Debug, Deserialize)]
pub(crate) struct PullRun {
    pub(crate) id: u64,
    pub(crate) status: String,
    pub(crate) event: String,
    pub(crate) head_sha: String,
    pub(crate) run_attempt: u32,
    pub(crate) run_started_at: Option<String>,
    pub(crate) html_url: Option<String>,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub(crate) pull_requests: Vec<Linked>,
    pub(crate) head_repository: Option<HeadRepository>,
}

fn utc_time(text: &str) -> bool {
    text.len() == 20
        && text.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            10 => byte == b'T',
            13 | 16 => byte == b':',
            19 => byte == b'Z',
            _ => byte.is_ascii_digit(),
        })
}

pub(crate) fn newest_first<'a>(
    page: &'a ApiPage<PullRun>,
    head: &str,
    except: Option<u64>,
) -> Result<Vec<&'a PullRun>, CiError> {
    if page.total_count > page.items.len() {
        return Err(CiError::new(format!(
            "this commit has {} runs of this workflow and one page lists {}, so the newest real run cannot be told; push a new commit",
            page.total_count,
            page.items.len()
        )));
    }
    let mut listed: Vec<&PullRun> = page
        .items
        .iter()
        .filter(|run| run.event == "pull_request" && run.head_sha == head && Some(run.id) != except)
        .collect();
    if let Some(run) = listed.iter().find(|run| run.run_attempt != 1) {
        return Err(CiError::new(format!(
            "run {} of this commit is a re-run (attempt {}), so no verdict is taken from this commit's runs; push a commit or add the ci:run label again for a real run: {}",
            run.id,
            run.run_attempt,
            run.html_url.as_deref().unwrap_or_default()
        )));
    }
    if let Some(run) = listed.iter().find(|run| {
        run.run_started_at
            .as_deref()
            .is_some_and(|at| !utc_time(at))
    }) {
        return Err(CiError::new(format!(
            "run {} has a start time that is not a UTC time, so the newest run cannot be told",
            run.id
        )));
    }
    listed.sort_by_key(|run| {
        Reverse((
            run.run_started_at.is_none(),
            run.run_started_at.clone(),
            run.id,
        ))
    });
    Ok(listed)
}
