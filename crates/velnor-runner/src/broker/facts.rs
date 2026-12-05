// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::context_value::{ContextValue, ordinal_ignore_case_eq};
use crate::job_message::AgentJobRequestMessage;
use crate::ref_name::qualified_ref;

use super::location::{is_loopback, server_key};

#[derive(Debug, thiserror::Error)]
pub(crate) enum FactsError {
    #[error("trusted facts: {0}")]
    Json(#[from] serde_json::Error),
    #[error("trusted facts: {field} is missing")]
    Missing { field: &'static str },
    #[error("trusted facts: {field} '{value}' is not valid")]
    Invalid { field: &'static str, value: String },
    #[error(
        "trusted facts: sha '{0}' is a SHA-256 commit id; SHA-256 repositories are not supported by velnor-runner"
    )]
    Sha256(String),
    #[error("{0}")]
    MirrorKey(String),
}

fn valid_part(part: &str) -> bool {
    !matches!(part, "" | "." | "..")
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'+'))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct RepoName(String);

impl RepoName {
    pub(crate) fn owner_and_name(&self) -> (&str, &str) {
        self.0.split_once('/').unwrap_or_default()
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for RepoName {
    type Error = FactsError;

    fn try_from(value: String) -> Result<Self, FactsError> {
        match value.split_once('/') {
            Some((owner, name)) if valid_part(owner) && valid_part(name) => Ok(Self(value)),
            _ => Err(FactsError::Invalid {
                field: "repository",
                value,
            }),
        }
    }
}

impl From<RepoName> for String {
    fn from(value: RepoName) -> Self {
        value.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct CommitId(String);

impl CommitId {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for CommitId {
    type Error = FactsError;

    fn try_from(value: String) -> Result<Self, FactsError> {
        let hex = value.bytes().all(|byte| byte.is_ascii_hexdigit());
        if hex && value.len() == 40 {
            Ok(Self(value.to_ascii_lowercase()))
        } else if hex && value.len() == 64 {
            Err(FactsError::Sha256(value))
        } else {
            Err(FactsError::Invalid {
                field: "sha",
                value,
            })
        }
    }
}

impl From<CommitId> for String {
    fn from(value: CommitId) -> Self {
        value.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct ServerUrl(Url);

impl ServerUrl {
    pub(crate) fn url(&self) -> &Url {
        &self.0
    }
}

impl TryFrom<String> for ServerUrl {
    type Error = FactsError;

    fn try_from(value: String) -> Result<Self, FactsError> {
        let invalid = |value: String| FactsError::Invalid {
            field: "server_url",
            value,
        };
        match Url::parse(&value) {
            Ok(url) if matches!(url.scheme(), "https" | "http" | "file") => {
                let origin = format!("{}://{}", url.scheme(), url.host_str().unwrap_or_default());
                if !url.username().is_empty() || url.password().is_some() {
                    Err(invalid(format!("{origin} (credentials are not allowed)")))
                } else if url.query().is_some() || url.fragment().is_some() {
                    Err(invalid(format!(
                        "{origin} (a query or a fragment is not allowed)"
                    )))
                } else if url.scheme() == "http" && !is_loopback(&url) {
                    Err(invalid(format!(
                        "the server URL {origin} uses http; the checkout token is sent only over https"
                    )))
                } else {
                    server_key(&url)
                        .map(|_| Self(url))
                        .map_err(|error| FactsError::MirrorKey(error.to_string()))
                }
            }
            _ => Err(invalid("not an http, https or file URL".to_owned())),
        }
    }
}

impl From<ServerUrl> for String {
    fn from(value: ServerUrl) -> Self {
        value.0.into()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PullRequestHead {
    SameRepository,
    Fork,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum TrustedEvent {
    Branch {
        branch: String,
    },
    Tag {
        name: String,
    },
    PullRequest {
        number: u64,
        base_branch: String,
        head: PullRequestHead,
    },
    MergeGroup {
        queue_branch: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrustedFacts {
    pub(crate) repository_id: NonZeroU64,
    pub(crate) repository: RepoName,
    pub(crate) server_url: ServerUrl,
    pub(crate) default_branch: String,
    pub(crate) sha: CommitId,
    pub(crate) run_id: u64,
    pub(crate) run_attempt: u32,
    pub(crate) event_name: String,
    pub(crate) event: TrustedEvent,
}

fn text<'a>(github: &'a ContextValue, path: &[&str]) -> Option<&'a str> {
    let mut value = github;
    for key in path {
        value = value.get(key)?;
    }
    match value {
        ContextValue::String(text) => Some(text),
        _ => None,
    }
}

fn number<T: std::str::FromStr + Default>(github: &ContextValue, key: &str) -> T {
    text(github, &[key])
        .and_then(|text| text.parse().ok())
        .unwrap_or_default()
}

fn id(github: &ContextValue, path: &[&str]) -> Option<u64> {
    let mut value = github;
    for key in path {
        value = value.get(key)?;
    }
    match value {
        ContextValue::String(text) => text.parse().ok(),
        ContextValue::Number(number) => number.as_u64(),
        _ => None,
    }
}

fn pull_request_head(
    github: &ContextValue,
    repository_id: NonZeroU64,
    repository: &RepoName,
) -> Result<PullRequestHead, FactsError> {
    let Some(name) = text(
        github,
        &["event", "pull_request", "head", "repo", "full_name"],
    ) else {
        return Ok(PullRequestHead::Fork);
    };
    let name = RepoName::try_from(name.to_owned())?;
    let same = match id(github, &["event", "pull_request", "head", "repo", "id"]) {
        Some(head) => head == repository_id.get(),
        None => name.as_str().eq_ignore_ascii_case(repository.as_str()),
    };
    Ok(if same {
        PullRequestHead::SameRepository
    } else {
        PullRequestHead::Fork
    })
}

fn required<'a>(github: &'a ContextValue, field: &'static str) -> Result<&'a str, FactsError> {
    text(github, &[field]).ok_or(FactsError::Missing { field })
}

fn event_of(
    github: &ContextValue,
    repository_id: NonZeroU64,
    repository: &RepoName,
) -> Result<TrustedEvent, FactsError> {
    let raw = required(github, "ref")?;
    let git_ref = qualified_ref(raw);
    let pull = git_ref
        .strip_prefix("refs/pull/")
        .and_then(|rest| rest.strip_suffix("/merge"))
        .and_then(|number| number.parse().ok());
    if let Some(number) = pull {
        return Ok(TrustedEvent::PullRequest {
            number,
            base_branch: text(github, &["base_ref"]).unwrap_or_default().to_owned(),
            head: pull_request_head(github, repository_id, repository)?,
        });
    }
    if let Some(name) = git_ref.strip_prefix("refs/tags/") {
        return Ok(TrustedEvent::Tag {
            name: name.to_owned(),
        });
    }
    match git_ref.strip_prefix("refs/heads/") {
        Some(branch) if branch.starts_with("gh-readonly-queue/") => Ok(TrustedEvent::MergeGroup {
            queue_branch: branch.to_owned(),
        }),
        Some(branch) => Ok(TrustedEvent::Branch {
            branch: branch.to_owned(),
        }),
        None => Err(FactsError::Invalid {
            field: "ref",
            value: git_ref.into_owned(),
        }),
    }
}

impl TrustedFacts {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, FactsError> {
        Ok(serde_json::from_slice(bytes)?)
    }

    pub(crate) fn from_job_message(message: &AgentJobRequestMessage) -> Result<Self, FactsError> {
        let contexts = message
            .materialize_context_values_ordered()
            .map_err(|error| FactsError::Invalid {
                field: "context",
                value: format!("{error:#}"),
            })?;
        let github = contexts
            .expose()
            .iter()
            .rfind(|(name, _)| ordinal_ignore_case_eq(name, "github"))
            .map(|(_, value)| value)
            .ok_or(FactsError::Missing {
                field: "github context",
            })?;
        let repository = RepoName::try_from(required(github, "repository")?.to_owned())?;
        let repository_id = id(github, &["repository_id"])
            .and_then(NonZeroU64::new)
            .ok_or(FactsError::Missing {
                field: "repository_id",
            })?;
        let event = event_of(github, repository_id, &repository)?;
        Ok(Self {
            repository_id,
            server_url: ServerUrl::try_from(required(github, "server_url")?.to_owned())?,
            default_branch: text(github, &["event", "repository", "default_branch"])
                .unwrap_or_default()
                .to_owned(),
            sha: CommitId::try_from(required(github, "sha")?.to_owned())?,
            run_id: number(github, "run_id"),
            run_attempt: number(github, "run_attempt"),
            event_name: required(github, "event_name")?.to_owned(),
            repository,
            event,
        })
    }

    pub(crate) fn clone_url(&self) -> String {
        format!(
            "{}/{}.git",
            self.server_url.url().as_str().trim_end_matches('/'),
            self.repository.as_str()
        )
    }

    pub(crate) fn may_write_stores(&self) -> bool {
        matches!(
            (self.event_name.as_str(), &self.event),
            (
                "push" | "schedule" | "workflow_dispatch" | "repository_dispatch" | "release",
                TrustedEvent::Branch { .. } | TrustedEvent::Tag { .. },
            ) | (
                "pull_request",
                TrustedEvent::PullRequest {
                    head: PullRequestHead::SameRepository,
                    ..
                },
            )
        )
    }

    pub(crate) fn git_ref(&self) -> String {
        match &self.event {
            TrustedEvent::Branch { branch: name }
            | TrustedEvent::MergeGroup { queue_branch: name } => format!("refs/heads/{name}"),
            TrustedEvent::Tag { name } => format!("refs/tags/{name}"),
            TrustedEvent::PullRequest { number, .. } => format!("refs/pull/{number}/merge"),
        }
    }

    pub(crate) fn sha_refspec(&self) -> Option<String> {
        match &self.event {
            TrustedEvent::Branch { .. } | TrustedEvent::MergeGroup { .. } => Some(format!(
                "+{sha}:refs/velnor/sha/{sha}",
                sha = self.sha.as_str()
            )),
            TrustedEvent::Tag { .. } | TrustedEvent::PullRequest { .. } => None,
        }
    }

    pub(crate) fn refspecs(&self, all_refs: bool) -> Vec<String> {
        let branch = |name: &str| format!("+refs/heads/{name}:refs/heads/{name}");
        let mut specs = match (&self.event, all_refs) {
            (_, true) => vec![
                "+refs/heads/*:refs/heads/*".to_owned(),
                "+refs/tags/*:refs/tags/*".to_owned(),
            ],
            (
                TrustedEvent::Branch { branch: name }
                | TrustedEvent::MergeGroup { queue_branch: name },
                false,
            ) => vec![branch(name)],
            (TrustedEvent::PullRequest { base_branch, .. }, false) => Some(base_branch)
                .filter(|name| !name.is_empty())
                .map(|name| branch(name))
                .into_iter()
                .collect(),
            (TrustedEvent::Tag { name }, false) => {
                vec![format!("+refs/tags/{name}:refs/tags/{name}")]
            }
        };
        if let TrustedEvent::PullRequest { number, .. } = &self.event {
            specs.push(format!("+{}:refs/pull/{number}/merge", self.sha.as_str()));
        }
        specs
    }
}

#[cfg(test)]
mod tests;
