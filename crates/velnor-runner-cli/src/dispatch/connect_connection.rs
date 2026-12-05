// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_host::{
    ConnectionId, KeychainReference, PullRequestRule, RepositoryConnection, RepositoryVisibility,
    ScaleSetSelector, SourcePolicy, WorkflowEvent,
};

use super::connect::{ConnectError, ConnectRequest};

pub(super) fn connection_from(
    request: &ConnectRequest<'_>,
    connection_id: ConnectionId,
    credential_ref: KeychainReference,
    visibility: RepositoryVisibility,
) -> Result<RepositoryConnection, ConnectError> {
    let scale_set = ScaleSetSelector::try_new(request.scale_set, &request.scale_set_labels)
        .map_err(|_| ConnectError::Config)?;
    let events = request
        .events
        .iter()
        .map(|event| parse_event(event))
        .collect::<Result<Vec<_>, _>>()?;
    let pull_request_rules = request
        .pull_request_rules
        .iter()
        .map(|rule| parse_pull_request_rule(rule))
        .collect::<Result<Vec<_>, _>>()?;
    let mode = match request.source_policy_mode {
        "repository" => velnor_runner_host::SourcePolicyMode::Repository,
        "branch-restricted" => velnor_runner_host::SourcePolicyMode::BranchRestricted,
        _ => return Err(ConnectError::Config),
    };
    let source_policy = SourcePolicy::try_new(
        mode,
        request.branches.clone(),
        request.tag_prefixes.clone(),
        events,
        pull_request_rules,
    )
    .map_err(|_| ConnectError::Config)?;
    let connection = RepositoryConnection::try_new(
        connection_id,
        request.repository_id,
        request.repo.to_owned(),
        credential_ref,
        scale_set,
        source_policy,
    )
    .map_err(|_| ConnectError::Config)?
    .with_repository_visibility(visibility);
    match request.organization {
        Some(organization) => connection
            .with_organization_group(organization, request.runner_group)
            .map_err(|_| ConnectError::Config),
        None if request.runner_group.is_some() => Err(ConnectError::Config),
        None => Ok(connection),
    }
}

fn parse_event(value: &str) -> Result<WorkflowEvent, ConnectError> {
    match value {
        "pull_request" => Ok(WorkflowEvent::PullRequest),
        "push" => Ok(WorkflowEvent::Push),
        "merge_group" => Ok(WorkflowEvent::MergeGroup),
        "schedule" => Ok(WorkflowEvent::Schedule),
        "workflow_dispatch" => Ok(WorkflowEvent::WorkflowDispatch),
        "release" => Ok(WorkflowEvent::Release),
        _ => Err(ConnectError::Config),
    }
}

fn parse_pull_request_rule(value: &str) -> Result<PullRequestRule, ConnectError> {
    let parts = value.splitn(5, ':').collect::<Vec<_>>();
    if parts.len() != 5 {
        return Err(ConnectError::Config);
    }
    let number = if parts[0] == "*" {
        None
    } else {
        Some(parts[0].parse().map_err(|_| ConnectError::Config)?)
    };
    Ok(PullRequestRule {
        number,
        base_repository_id: parts[1].parse().map_err(|_| ConnectError::Config)?,
        base_branch: parts[2].to_owned(),
        head_repository_id: parts[3].parse().map_err(|_| ConnectError::Config)?,
        head_branch: parts[4].to_owned(),
    })
}
