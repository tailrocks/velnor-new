// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::SourceMetadata;
use velnor_runner_github::workflow_run::{
    RootWorkflowPath, VerifiedPullRequest, VerifiedWorkflowSource, WorkflowRefKind,
    WorkflowRunError, get_pull_request, get_workflow, get_workflow_run, verify_pull_request,
    verify_workflow_source,
};

use crate::config::{
    ConnectionId, RepositoryConnection, SourcePolicy, SourcePolicyMode, WorkflowEvent,
};
use crate::journal::SourceAuthorizationBinding;
use crate::launch::execution_authorization::SourceFault;
use sha2::{Digest, Sha256};
use velnor_runner_github::Transport;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AuthorizedSourceReceipt {
    connection_id: ConnectionId,
    scale_set_id: i64,
    binding_digest: String,
    request_id: i64,
    message_id: i64,
    source: VerifiedWorkflowSource,
    policy_mode: SourcePolicyMode,
    already_assigned: bool,
}

impl AuthorizedSourceReceipt {
    #[must_use]
    pub(crate) fn connection_id(&self) -> &ConnectionId {
        &self.connection_id
    }

    #[must_use]
    pub(crate) const fn scale_set_id(&self) -> i64 {
        self.scale_set_id
    }

    #[must_use]
    pub(crate) fn binding_digest(&self) -> &str {
        &self.binding_digest
    }

    #[must_use]
    pub(crate) const fn request_id(&self) -> i64 {
        self.request_id
    }

    #[must_use]
    pub(crate) const fn message_id(&self) -> i64 {
        self.message_id
    }

    #[must_use]
    pub(crate) const fn source(&self) -> &VerifiedWorkflowSource {
        &self.source
    }

    #[must_use]
    pub(crate) const fn policy_mode(&self) -> SourcePolicyMode {
        self.policy_mode
    }

    #[must_use]
    pub(crate) const fn already_assigned(&self) -> bool {
        self.already_assigned
    }

    #[must_use]
    pub(crate) const fn with_already_assigned(mut self, already_assigned: bool) -> Self {
        self.already_assigned = already_assigned;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceBlock {
    Missing,

    ApiUnavailable,

    ResponseUnreadable,

    SourceMismatch,

    EventDenied,

    RefDenied,

    PullRequestDenied,

    ForkPullRequestDenied,

    ClosedWorldUnproven,
}

impl SourceBlock {
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::Missing => "source_metadata_missing",
            Self::ApiUnavailable => "source_api_unavailable",
            Self::ResponseUnreadable => "source_response_unreadable",
            Self::SourceMismatch => "source_mismatch",
            Self::EventDenied => "event_denied",
            Self::RefDenied => "ref_denied",
            Self::PullRequestDenied => "pull_request_denied",
            Self::ForkPullRequestDenied => "fork_pull_request_denied",
            Self::ClosedWorldUnproven => "closed_world_unproven",
        }
    }
}

pub(super) fn authorize_job_with_transport<T: Transport + ?Sized>(
    connection: &RepositoryConnection,
    binding: &SourceAuthorizationBinding,
    source: &SourceMetadata,
    request_id: i64,
    message_id: i64,
    token: &str,
    transport: &mut T,
) -> Result<AuthorizedSourceReceipt, SourceBlock> {
    verify_binding(connection, binding)?;
    if request_id <= 0 || message_id < 0 {
        return Err(SourceBlock::Missing);
    }
    let verified = authorize_source(connection, source, token, transport)?;
    Ok(AuthorizedSourceReceipt {
        connection_id: binding.connection_id().clone(),
        scale_set_id: binding.scale_set_id(),
        binding_digest: binding.binding_digest().to_owned(),
        request_id,
        message_id,
        source: verified,
        policy_mode: connection.source_policy.mode,
        already_assigned: false,
    })
}

pub(crate) fn authorize_source<T: Transport + ?Sized>(
    connection: &RepositoryConnection,
    source: &SourceMetadata,
    token: &str,
    transport: &mut T,
) -> Result<VerifiedWorkflowSource, SourceBlock> {
    let complete = source.complete().ok_or(SourceBlock::Missing)?;
    let (owner, repository) = split_repository(&connection.repository)?;
    let run = get_workflow_run(
        transport,
        owner,
        repository,
        complete.workflow_run_id,
        token,
    )
    .map_err(lookup_block)?;
    let target = connection
        .repository_target()
        .map_err(|_| SourceBlock::SourceMismatch)?;
    let workflow = get_workflow(transport, target, run.workflow_id, token).map_err(lookup_block)?;
    let job_revision =
        velnor_resource_probe::workflow_ref::split_qualified(complete.job_workflow_ref)
            .map_or("", |(_, revision)| revision);
    let root = RootWorkflowPath::from_run(workflow, &run, target, &[job_revision])
        .ok_or(SourceBlock::SourceMismatch)?;
    let verified = verify_workflow_source(complete, &run, &root, target)
        .map_err(|_| SourceBlock::SourceMismatch)?;
    authorize_policy(&connection.source_policy, &verified)?;
    if verified.event_name == "pull_request" {
        verify_pull(connection, transport, token, &run, &verified)?;
    }
    Ok(verified)
}

fn lookup_block(error: WorkflowRunError) -> SourceBlock {
    match SourceFault::lookup(error) {
        SourceFault::Retryable(_) => SourceBlock::ApiUnavailable,
        SourceFault::Unreadable => SourceBlock::ResponseUnreadable,
        SourceFault::Final(_) => SourceBlock::SourceMismatch,
    }
}

fn verify_binding(
    connection: &RepositoryConnection,
    binding: &SourceAuthorizationBinding,
) -> Result<(), SourceBlock> {
    if binding.connection_id() != &connection.connection_id {
        return Err(SourceBlock::SourceMismatch);
    }
    let identity = connection
        .canonical_identity_bytes()
        .map_err(|_| SourceBlock::SourceMismatch)?;
    let digest = lower_hex(&Sha256::digest(identity));
    if binding.scale_set_id() <= 0 || binding.binding_digest() != digest {
        return Err(SourceBlock::SourceMismatch);
    }
    Ok(())
}

fn lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(char::from(HEX[usize::from(byte >> 4)]));
        output.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    output
}

fn verify_pull(
    connection: &RepositoryConnection,
    transport: &mut (impl Transport + ?Sized),
    token: &str,
    run: &velnor_runner_github::workflow_run::WorkflowRun,
    verified: &VerifiedWorkflowSource,
) -> Result<VerifiedPullRequest, SourceBlock> {
    let number = verified
        .job_workflow
        .reference
        .strip_prefix("refs/pull/")
        .and_then(|value| value.strip_suffix("/merge"))
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|value| *value > 0)
        .ok_or(SourceBlock::PullRequestDenied)?;
    let (owner, repository) = split_repository(&connection.repository)?;
    let pull =
        get_pull_request(transport, owner, repository, number, token).map_err(lookup_block)?;
    let verified_pull = verify_pull_request(run, &pull, connection.repository_id)
        .map_err(|_| SourceBlock::PullRequestDenied)?;
    match connection.source_policy.mode {
        SourcePolicyMode::Repository
            if verified_pull.head_repository_id != verified_pull.base_repository_id =>
        {
            return Err(SourceBlock::ForkPullRequestDenied);
        }
        SourcePolicyMode::Repository => {}
        SourcePolicyMode::BranchRestricted => {
            if !connection
                .source_policy
                .pull_request_rules
                .iter()
                .any(|rule| pull_rule_matches(rule, &verified_pull))
            {
                return Err(SourceBlock::PullRequestDenied);
            }
        }
    }
    Ok(verified_pull)
}

fn authorize_policy(
    policy: &SourcePolicy,
    source: &VerifiedWorkflowSource,
) -> Result<(), SourceBlock> {
    let event = match source.event_name.as_str() {
        "pull_request" => WorkflowEvent::PullRequest,
        "push" => WorkflowEvent::Push,
        "merge_group" => WorkflowEvent::MergeGroup,
        "schedule" => WorkflowEvent::Schedule,
        "workflow_dispatch" => WorkflowEvent::WorkflowDispatch,
        "release" => WorkflowEvent::Release,
        _ => return Err(SourceBlock::EventDenied),
    };
    if !policy.events.contains(&event) {
        return Err(SourceBlock::EventDenied);
    }
    if policy.mode == SourcePolicyMode::Repository {
        return Ok(());
    }
    if event == WorkflowEvent::PullRequest {
        return (source.job_workflow.kind == WorkflowRefKind::PullRequest)
            .then_some(())
            .ok_or(SourceBlock::RefDenied);
    }
    if source_ref_allowed(policy, source, event) {
        Ok(())
    } else {
        Err(SourceBlock::RefDenied)
    }
}

fn source_ref_allowed(
    policy: &SourcePolicy,
    source: &VerifiedWorkflowSource,
    event: WorkflowEvent,
) -> bool {
    match source.job_workflow.kind {
        WorkflowRefKind::Branch => allowed_branch(policy, source),
        WorkflowRefKind::Tag if matches!(event, WorkflowEvent::Push | WorkflowEvent::Release) => {
            allowed_tag(policy, source)
        }
        WorkflowRefKind::MergeQueue if event == WorkflowEvent::MergeGroup => {
            allowed_head_branch(policy, source)
        }
        WorkflowRefKind::Commit if event == WorkflowEvent::Push => {
            source.job_workflow.reference == source.head_sha && allowed_head_branch(policy, source)
        }
        WorkflowRefKind::PullRequest
        | WorkflowRefKind::MergeQueue
        | WorkflowRefKind::Other
        | WorkflowRefKind::Tag
        | WorkflowRefKind::Commit => false,
    }
}

fn allowed_branch(policy: &SourcePolicy, source: &VerifiedWorkflowSource) -> bool {
    source
        .job_workflow
        .reference
        .strip_prefix("refs/heads/")
        .is_some_and(|branch| {
            source.head_branch.as_deref() == Some(branch)
                && policy.branches.iter().any(|allowed| allowed == branch)
        })
}

fn allowed_head_branch(policy: &SourcePolicy, source: &VerifiedWorkflowSource) -> bool {
    source
        .head_branch
        .as_ref()
        .is_some_and(|branch| policy.branches.iter().any(|allowed| allowed == branch))
}

fn allowed_tag(policy: &SourcePolicy, source: &VerifiedWorkflowSource) -> bool {
    source
        .job_workflow
        .reference
        .strip_prefix("refs/tags/")
        .is_some_and(|tag| {
            source.head_branch.as_deref() == Some(tag)
                && policy
                    .tag_prefixes
                    .iter()
                    .any(|prefix| tag.starts_with(prefix))
        })
}

fn pull_rule_matches(rule: &crate::config::PullRequestRule, pull: &VerifiedPullRequest) -> bool {
    rule.number
        .is_none_or(|number| i64::try_from(number).is_ok_and(|number| number == pull.number))
        && rule.base_repository_id == pull.base_repository_id
        && rule.base_branch == pull.base_ref
        && rule.head_repository_id == pull.head_repository_id
        && rule.head_branch == pull.head_ref
}

fn split_repository(repository: &str) -> Result<(&str, &str), SourceBlock> {
    let Some((owner, name)) = repository.split_once('/') else {
        return Err(SourceBlock::SourceMismatch);
    };
    if owner.is_empty() || name.is_empty() || name.contains('/') {
        return Err(SourceBlock::SourceMismatch);
    }
    Ok((owner, name))
}

#[cfg(test)]
mod authorize_tests;
