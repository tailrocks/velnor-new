// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;
use velnor_model::VerdictRecord;

use crate::error::CiError;
use crate::merge_group::commit;
use crate::verdict_pull::{Linked, Repository};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarryTarget {
    number: u64,
    base_ref: String,
    repository: String,
}

#[derive(Deserialize)]
struct Event {
    pull_request: EventPull,
}

#[derive(Deserialize)]
struct EventPull {
    number: u64,
    head: EventHead,
    base: EventBase,
}

#[derive(Deserialize)]
struct EventHead {
    sha: String,
    repo: Option<Repository>,
}

#[derive(Deserialize)]
struct EventBase {
    #[serde(rename = "ref", default)]
    reference: Option<String>,
    repo: Option<Repository>,
}

fn named(repository: Option<Repository>, what: &str) -> Result<String, CiError> {
    repository
        .map(|repo| repo.full_name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| {
            CiError::new(format!(
                "the pull request event has no {what} repository, so no verdict is carried"
            ))
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeadRepository {
    Same,
    Other,
    Unnamed,
}

impl CarryTarget {
    pub fn from_event(payload: &[u8], head_sha: &str) -> Result<Self, CiError> {
        let event: Event = serde_json::from_slice(payload).map_err(|error| {
            CiError::new(format!(
                "GITHUB_EVENT_PATH is not a pull request event with number, head.sha, head.repo.full_name, base.ref and base.repo.full_name: {error}"
            ))
        })?;
        let pull = event.pull_request;
        let repository = named(pull.head.repo, "head")?;
        let base_repository = named(pull.base.repo, "base")?;
        if !commit(&pull.head.sha) {
            return Err(CiError::new(
                "the pull request event head.sha is not a commit sha",
            ));
        }
        let base_ref = pull
            .base
            .reference
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| {
                CiError::new("the pull request event has no base.ref, so no verdict is carried")
            })?;
        if !pull.head.sha.eq_ignore_ascii_case(head_sha) {
            return Err(CiError::new(format!(
                "the pull request event head.sha {} is not VELNOR_HEAD_SHA {head_sha}, so no verdict is carried",
                pull.head.sha.to_ascii_lowercase()
            )));
        }
        if !repository.eq_ignore_ascii_case(&base_repository) {
            return Err(CiError::new(format!(
                "this pull request comes from the fork {repository}, and a verdict is never carried into a fork pull request; the Required check needs a real run of this commit"
            )));
        }
        Ok(Self {
            number: pull.number,
            base_ref,
            repository,
        })
    }

    pub(crate) fn owns(&self, record: &VerdictRecord<'_>) -> bool {
        record.number == self.number && record.base_ref == self.base_ref
    }

    pub(crate) fn moved_to<'a>(&self, linked: &'a [Linked]) -> Option<&'a str> {
        linked
            .iter()
            .filter(|pull| pull.number == self.number)
            .filter_map(Linked::base_ref)
            .find(|name| *name != self.base_ref)
    }

    pub(crate) fn head_repository(&self, repository: Option<&Repository>) -> HeadRepository {
        match repository.map(|repo| repo.full_name.trim()) {
            None | Some("") => HeadRepository::Unnamed,
            Some(name) if name.eq_ignore_ascii_case(&self.repository) => HeadRepository::Same,
            Some(_) => HeadRepository::Other,
        }
    }
}
