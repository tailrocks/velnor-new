// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;

use crate::error::CiError;

/// A pull request, as the current `pull_request` event names it: the number, the repository the
/// head lives in and the base commit. A run may stand in for this run only when it names the same
/// three, because the same head commit under another pull request, base or fork builds another
/// merge result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullIdentity {
    number: u64,
    head_repository: String,
    base_sha: String,
}

#[derive(Deserialize)]
struct Event {
    pull_request: EventPull,
}

#[derive(Deserialize)]
struct EventPull {
    number: u64,
    head: EventHead,
    base: Base,
}

#[derive(Deserialize)]
struct EventHead {
    repo: Option<HeadRepository>,
}

#[derive(Debug, Deserialize)]
pub struct HeadRepository {
    full_name: String,
}

#[derive(Debug, Deserialize)]
pub struct Base {
    sha: String,
}

#[derive(Debug, Deserialize)]
pub struct Linked {
    number: u64,
    base: Option<Base>,
}

fn is_sha(text: &str) -> bool {
    text.len() >= 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl PullIdentity {
    pub fn from_event(payload: &[u8]) -> Result<Self, CiError> {
        let event: Event = serde_json::from_slice(payload).map_err(|error| {
            CiError::new(format!(
                "GITHUB_EVENT_PATH is not a pull request event with number, head.repo.full_name and base.sha: {error}"
            ))
        })?;
        let pull = event.pull_request;
        let head_repository = pull
            .head
            .repo
            .map(|repo| repo.full_name)
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                CiError::new(
                    "the pull request event has no head repository, so no verdict is carried",
                )
            })?;
        if !is_sha(&pull.base.sha) {
            return Err(CiError::new(
                "the pull request event base.sha is not a commit sha",
            ));
        }
        Ok(Self {
            number: pull.number,
            head_repository,
            base_sha: pull.base.sha,
        })
    }

    /// Whether a run of this workflow was started for this pull request, from this head
    /// repository, on this base. A run that does not say so (a fork run lists no pull request)
    /// is not this pull request's.
    pub(crate) fn owns(&self, linked: &[Linked], head_repository: Option<&HeadRepository>) -> bool {
        head_repository
            .is_some_and(|repo| repo.full_name.eq_ignore_ascii_case(&self.head_repository))
            && linked.iter().any(|pull| {
                pull.number == self.number
                    && pull
                        .base
                        .as_ref()
                        .is_some_and(|base| base.sha.eq_ignore_ascii_case(&self.base_sha))
            })
    }
}
