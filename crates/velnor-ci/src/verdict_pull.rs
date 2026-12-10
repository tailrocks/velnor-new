// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;

use crate::error::CiError;
use crate::merge_group::commit;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullIdentity {
    number: u64,
    base_repository: String,
    base_sha: String,
    base_ref: String,
    head_repository: String,
}

#[derive(Deserialize)]
struct Event {
    pull_request: EventPull,
}

#[derive(Deserialize)]
struct EventPull {
    number: u64,
    head: EventSide,
    base: EventSide,
}

#[derive(Deserialize)]
struct EventSide {
    sha: String,
    repo: Option<Repository>,
    #[serde(rename = "ref", default)]
    reference: Option<String>,
}

pub fn null_as_empty<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Deserialize)]
pub struct Repository {
    pub full_name: String,
}

#[derive(Debug, Deserialize)]
pub struct Linked {
    pub(crate) number: u64,
    base: Option<LinkedBase>,
}

#[derive(Debug, Deserialize)]
struct LinkedBase {
    sha: String,
    repo: Option<LinkedRepository>,
}

#[derive(Debug, Deserialize)]
struct LinkedRepository {
    url: String,
}

fn repository_of(url: &str) -> Option<&str> {
    let trimmed = url.trim_end_matches('/');
    let mut parts = trimmed.rsplitn(3, '/');
    let (name, owner, route) = (parts.next()?, parts.next()?, parts.next()?);
    (route.ends_with("/repos") && !owner.is_empty() && !name.is_empty())
        .then(|| &trimmed[trimmed.len() - owner.len() - 1 - name.len()..])
}

fn named(side: EventSide, what: &str) -> Result<(String, String), CiError> {
    let repository = side
        .repo
        .map(|repo| repo.full_name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| {
            CiError::new(format!(
                "the pull request event has no {what} repository, so no verdict is carried"
            ))
        })?;
    if !commit(&side.sha) {
        return Err(CiError::new(format!(
            "the pull request event {what}.sha is not a commit sha"
        )));
    }
    Ok((repository, side.sha.to_ascii_lowercase()))
}

impl PullIdentity {
    #[must_use]
    pub fn new(number: u64, base_repository: &str, base_sha: &str, head_repository: &str) -> Self {
        Self {
            number,
            base_repository: base_repository.to_owned(),
            base_sha: base_sha.to_ascii_lowercase(),
            base_ref: String::new(),
            head_repository: head_repository.to_owned(),
        }
    }

    pub fn from_event(payload: &[u8], head_sha: &str) -> Result<Self, CiError> {
        let event: Event = serde_json::from_slice(payload).map_err(|error| {
            CiError::new(format!(
                "GITHUB_EVENT_PATH is not a pull request event with number, head.sha, head.repo.full_name, base.sha and base.repo.full_name: {error}"
            ))
        })?;
        let pull = event.pull_request;
        let base_ref = pull
            .base
            .reference
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        let (head_repository, event_head) = named(pull.head, "head")?;
        let (base_repository, base_sha) = named(pull.base, "base")?;
        let base_ref = base_ref.ok_or_else(|| {
            CiError::new("the pull request event has no base.ref, so no verdict is carried")
        })?;
        if event_head != head_sha.to_ascii_lowercase() {
            return Err(CiError::new(format!(
                "the pull request event head.sha {event_head} is not VELNOR_HEAD_SHA {head_sha}, so no verdict is carried"
            )));
        }
        if !head_repository.eq_ignore_ascii_case(&base_repository) {
            return Err(CiError::new(format!(
                "this pull request comes from the fork {head_repository}, and a verdict is never carried into a fork pull request; the Required check needs a real run of this commit"
            )));
        }
        Ok(Self {
            base_ref,
            ..Self::new(pull.number, &base_repository, &base_sha, &head_repository)
        })
    }

    pub(crate) fn base_ref(&self) -> &str {
        &self.base_ref
    }

    #[must_use]
    pub(crate) fn on_base(&self, base_sha: &str) -> Self {
        Self {
            base_sha: base_sha.to_ascii_lowercase(),
            ..self.clone()
        }
    }

    pub(crate) fn owns(&self, linked: &[Linked], head_repository: Option<&Repository>) -> bool {
        head_repository.is_some_and(|repo| {
            repo.full_name
                .trim()
                .eq_ignore_ascii_case(&self.head_repository)
        }) && matches!(linked, [pull] if pull.number == self.number
        && pull.base.as_ref().is_some_and(|base| {
            base.sha.eq_ignore_ascii_case(&self.base_sha)
                && base
                    .repo
                    .as_ref()
                    .and_then(|repo| repository_of(&repo.url))
                    .is_some_and(|name| name.eq_ignore_ascii_case(&self.base_repository))
        }))
    }

    pub(crate) fn is_foreign(
        &self,
        linked: &[Linked],
        head_repository: Option<&Repository>,
    ) -> bool {
        matches!(linked, [pull] if pull.number != self.number)
            || head_repository.is_some_and(|repo| {
                let name = repo.full_name.trim();
                !name.is_empty() && !name.eq_ignore_ascii_case(&self.head_repository)
            })
    }
}
