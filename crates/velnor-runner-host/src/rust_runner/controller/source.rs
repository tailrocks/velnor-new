// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Instant;

use velnor_runner_github::SourceMetadata;
use velnor_runner_github::workflow_run::{
    VerifiedWorkflowSource, WorkflowRun, WorkflowRunError, get_pull_request, get_repository,
    get_workflow_run_attempt,
};

use crate::config::{ApprovedJobAuthorityPolicy, RepositoryConnection};
use crate::error::HostError;
use crate::https::HttpsTransport;
use crate::launch::execution_authorization::{
    PullClaim, SourceClaim, SourceFault, VerifiedWorkflowIdentity, verify_source_claim,
};
use crate::launch::steps::source::{SourceBlock, authorize_source};
use crate::rust_runner::{PullRequestHead, TrustedEvent, TrustedFacts, Verified};

const GITHUB_API: &str = "https://api.github.com";
const GITHUB_SERVER_URL: &str = "https://github.com";
const CROSS_REPOSITORY: &str = "cross_repository";
const IDENTITY: Refusal = Refusal::Blocked("identity");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refusal {
    Blocked(&'static str),
    Unavailable(&'static str),
    Unreadable(&'static str),
}

impl Refusal {
    pub(super) const fn code(self) -> &'static str {
        match self {
            Self::Blocked(code) | Self::Unavailable(code) | Self::Unreadable(code) => code,
        }
    }

    const fn blocked(error: HostError) -> Self {
        Self::Blocked(error.code())
    }

    fn lookup(error: WorkflowRunError) -> Self {
        SourceFault::lookup(error).into()
    }
}

impl From<SourceFault> for Refusal {
    fn from(fault: SourceFault) -> Self {
        match fault {
            SourceFault::Retryable(code) => Self::Unavailable(code),
            SourceFault::Unreadable => Self::Unreadable(SourceBlock::ResponseUnreadable.code()),
            SourceFault::Final(error) => Self::blocked(error),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct GrantedPull {
    number: u64,
    base_ref: String,
    head_repository_id: i64,
    head_repository: String,
}

pub(super) struct LaunchGrant {
    repository_id: u64,
    repository: String,
    server_url: &'static str,
    default_branch: String,
    fetched_default_branch: bool,
    event: String,
    event_ref: String,
    tested_sha: String,
    run_id: u64,
    run_attempt: u32,
    pull_request: Option<GrantedPull>,
    workflow_closure: Vec<VerifiedWorkflowIdentity>,
}

impl LaunchGrant {
    pub(super) fn default_branch(&self) -> &str {
        &self.default_branch
    }

    pub(super) const fn fetched_default_branch(&self) -> bool {
        self.fetched_default_branch
    }

    fn pull_request_head(&self, pull: &GrantedPull) -> Option<PullRequestHead> {
        (u64::try_from(pull.head_repository_id).ok() == Some(self.repository_id))
            .then_some(PullRequestHead::SameRepository)
    }

    pub(super) fn trusted_facts(&self) -> Option<TrustedFacts> {
        let event = match (self.event.as_str(), &self.pull_request) {
            ("pull_request", Some(pull)) => TrustedEvent::PullRequest {
                number: pull.number,
                base_branch: pull.base_ref.clone(),
                head: self.pull_request_head(pull)?,
            },
            ("pull_request", None) => return None,
            ("merge_group", _) => TrustedEvent::MergeGroup {
                queue_branch: self.event_ref.strip_prefix("refs/heads/")?.to_owned(),
            },
            _ => match (
                self.event_ref.strip_prefix("refs/tags/"),
                self.event_ref.strip_prefix("refs/heads/"),
            ) {
                (Some(name), _) => TrustedEvent::Tag {
                    name: name.to_owned(),
                },
                (None, Some(branch)) => TrustedEvent::Branch {
                    branch: branch.to_owned(),
                },
                (None, None) => return None,
            },
        };
        Some(TrustedFacts::new(Verified {
            repository_id: self.repository_id,
            repository: self.repository.clone(),
            server_url: self.server_url.to_owned(),
            default_branch: self.default_branch.clone(),
            sha: self.tested_sha.clone(),
            run_id: self.run_id,
            run_attempt: self.run_attempt,
            event_name: self.event.clone(),
            event,
        }))
    }

    pub(super) fn describe(&self) -> String {
        let pull = self.pull_request.as_ref().map_or_else(String::new, |pull| {
            format!(
                " pull_request={} base={} head_repository={}({})",
                pull.number, pull.base_ref, pull.head_repository, pull.head_repository_id
            )
        });
        let workflows = self
            .workflow_closure
            .iter()
            .map(|identity| format!("{}={}", identity.path(), identity.content_sha256()))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "repository={}({}) server={} default_branch={} event={} ref={} sha={} run={}/{}{pull} workflows={workflows}",
            self.repository,
            self.repository_id,
            self.server_url,
            self.default_branch,
            self.event,
            self.event_ref,
            self.tested_sha,
            self.run_id,
            self.run_attempt,
        )
    }
}

pub(super) fn check_offer(
    connection: &RepositoryConnection,
    policy: &ApprovedJobAuthorityPolicy,
    token: &str,
    source: &SourceMetadata,
    known_default_branch: Option<&str>,
    deadline: Instant,
) -> Result<LaunchGrant, Refusal> {
    let mut transport = HttpsTransport::with_deadline(GITHUB_API, deadline)
        .map_err(|_| Refusal::Unavailable("transport"))?;
    let verified = authorize_source(connection, source, token, &mut transport).map_err(
        |block| match block {
            SourceBlock::ApiUnavailable => Refusal::Unavailable(block.code()),
            SourceBlock::ResponseUnreadable => Refusal::Unreadable(block.code()),
            _ => Refusal::Blocked(block.code()),
        },
    )?;
    verify_launch_source(
        connection,
        policy,
        &verified,
        token,
        known_default_branch,
        deadline,
    )
}

pub(super) fn verify_launch_source(
    connection: &RepositoryConnection,
    policy: &ApprovedJobAuthorityPolicy,
    verified: &VerifiedWorkflowSource,
    token: &str,
    known_default_branch: Option<&str>,
    deadline: Instant,
) -> Result<LaunchGrant, Refusal> {
    let (owner, name) = connection.repository.split_once('/').ok_or(IDENTITY)?;
    let mut transport = HttpsTransport::with_deadline(GITHUB_API, deadline)
        .map_err(|_| Refusal::Unavailable("transport"))?;
    let run = get_workflow_run_attempt(
        &mut transport,
        owner,
        name,
        verified.workflow_run_id,
        verified.run_attempt,
        token,
    )
    .map_err(Refusal::lookup)?;
    if run.repository.id != connection.repository_id {
        return Err(Refusal::Blocked(CROSS_REPOSITORY));
    }
    let (claim, pull) = if verified.event_name == "pull_request" {
        pull_claim(&mut transport, connection, verified, &run, token)?
    } else {
        (
            branch_claim(connection, verified, &run).map_err(Refusal::blocked)?,
            None,
        )
    };
    if pull
        .as_ref()
        .is_some_and(|pull| pull.head_repository_id != connection.repository_id)
    {
        return Err(Refusal::Blocked(CROSS_REPOSITORY));
    }
    let checked = verify_source_claim(connection, policy, &claim, token, deadline)?;
    let (default_branch, fetched_default_branch) = match known_default_branch {
        Some(branch) => (branch.to_owned(), false),
        None => (default_branch(&mut transport, connection, token)?, true),
    };
    Ok(LaunchGrant {
        repository_id: claim.repository_id,
        repository: claim.repository_name,
        server_url: GITHUB_SERVER_URL,
        default_branch,
        fetched_default_branch,
        event: claim.event_name,
        event_ref: claim.event_ref,
        tested_sha: claim.tested_sha,
        run_id: claim.run_id,
        run_attempt: claim.run_attempt,
        pull_request: pull,
        workflow_closure: checked.closure.identities,
    })
}

fn default_branch(
    transport: &mut HttpsTransport,
    connection: &RepositoryConnection,
    token: &str,
) -> Result<String, Refusal> {
    let (owner, name) = connection.repository.split_once('/').ok_or(IDENTITY)?;
    let repository = get_repository(transport, owner, name, token).map_err(Refusal::lookup)?;
    if repository.id != connection.repository_id {
        return Err(IDENTITY);
    }
    repository
        .default_branch
        .filter(|branch| !branch.is_empty())
        .ok_or(IDENTITY)
}

fn base_claim(
    connection: &RepositoryConnection,
    verified: &VerifiedWorkflowSource,
    run: &WorkflowRun,
    event_ref: String,
    tested_sha: String,
) -> Result<SourceClaim, HostError> {
    Ok(SourceClaim {
        repository_id: u64::try_from(connection.repository_id).map_err(|_| HostError::Identity)?,
        repository_name: connection.repository.clone(),
        run_id: u64::try_from(verified.workflow_run_id).map_err(|_| HostError::Identity)?,
        run_attempt: u32::try_from(verified.run_attempt).map_err(|_| HostError::Identity)?,
        event_name: verified.event_name.clone(),
        workflow_ref: format!(
            "{}/{}@{event_ref}",
            connection.repository,
            root_workflow_path(&run.path, &connection.repository)?
        ),
        event_ref,
        workflow_sha: tested_sha.clone(),
        tested_sha,
        job_workflow_ref: verified.job_workflow_ref.clone(),
        workflow_source_sha: verified.workflow_source_sha.clone(),
        pull_request: None,
    })
}

fn branch_claim(
    connection: &RepositoryConnection,
    verified: &VerifiedWorkflowSource,
    run: &WorkflowRun,
) -> Result<SourceClaim, HostError> {
    let reference = verified.job_workflow.reference.as_str();
    let queue = verified.event_name == "merge_group" && reference.starts_with("refs/merge-queue/");
    if !(queue || reference.starts_with("refs/heads/") || reference.starts_with("refs/tags/")) {
        return Err(HostError::Identity);
    }
    let mut claim = base_claim(
        connection,
        verified,
        run,
        reference.to_owned(),
        run.head_sha.clone(),
    )?;
    if queue {
        let branch = run.head_branch.as_deref().ok_or(HostError::Identity)?;
        claim.event_ref = format!("refs/heads/{branch}");
    }
    Ok(claim)
}

fn pull_claim(
    transport: &mut HttpsTransport,
    connection: &RepositoryConnection,
    verified: &VerifiedWorkflowSource,
    run: &WorkflowRun,
    token: &str,
) -> Result<(SourceClaim, Option<GrantedPull>), Refusal> {
    let reference = verified.job_workflow.reference.as_str();
    let number = reference
        .strip_prefix("refs/pull/")
        .and_then(|value| value.strip_suffix("/merge"))
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|value| *value > 0)
        .ok_or(IDENTITY)?;
    let (owner, name) = connection.repository.split_once('/').ok_or(IDENTITY)?;
    let pull = get_pull_request(transport, owner, name, number, token).map_err(Refusal::lookup)?;
    let tested_sha = pull.merge_commit_sha.clone().ok_or(IDENTITY)?;
    let head_repository = pull.head.repository.as_ref().ok_or(IDENTITY)?;
    let number = u64::try_from(number).map_err(|_| IDENTITY)?;
    let mut claim = base_claim(connection, verified, run, reference.to_owned(), tested_sha)
        .map_err(Refusal::blocked)?;
    claim.pull_request = Some(PullClaim {
        number,
        base_ref: pull.base.reference.clone(),
        base_sha: pull.base.sha.clone(),
        head_ref: pull.head.reference.clone(),
        head_sha: pull.head.sha.clone(),
    });
    let granted = GrantedPull {
        number,
        base_ref: pull.base.reference.clone(),
        head_repository_id: head_repository.id,
        head_repository: head_repository.full_name.clone(),
    };
    Ok((claim, Some(granted)))
}

fn root_workflow_path(path: &str, repository: &str) -> Result<String, HostError> {
    const DIRECTORY: &str = ".github/workflows/";
    let path = path.strip_prefix("./").unwrap_or(path);
    let path = path.strip_prefix(&format!("{repository}/")).unwrap_or(path);
    let rest = path.strip_prefix(DIRECTORY).ok_or(HostError::Identity)?;
    let name = rest
        .split_once('/')
        .and_then(|(segment, _)| segment.rfind('@'))
        .map_or(rest, |at| &rest[..at]);
    Ok(format!("{DIRECTORY}{name}"))
}

#[cfg(test)]
pub(super) fn grant_for_tests(
    event: &str,
    event_ref: &str,
    head_repository_id: Option<i64>,
) -> LaunchGrant {
    LaunchGrant {
        repository_id: 42,
        repository: "owner/repo".to_owned(),
        server_url: GITHUB_SERVER_URL,
        default_branch: "main".to_owned(),
        fetched_default_branch: false,
        event: event.to_owned(),
        event_ref: event_ref.to_owned(),
        tested_sha: "0123456789abcdef0123456789abcdef01234567".to_owned(),
        run_id: 7,
        run_attempt: 2,
        pull_request: head_repository_id.map(|head_repository_id| GrantedPull {
            number: 7,
            base_ref: "main".to_owned(),
            head_repository_id,
            head_repository: "fork/repo".to_owned(),
        }),
        workflow_closure: Vec::new(),
    }
}

#[cfg(test)]
mod tests;
