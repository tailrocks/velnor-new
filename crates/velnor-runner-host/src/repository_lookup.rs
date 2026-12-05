// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::Transport;
use velnor_runner_github::workflow_run::{
    RepositoryTarget, RepositoryVisibility, WorkflowRunError, get_repository_identity,
};

use crate::error::HostError;
use crate::https::HttpsTransport;
use crate::listen::GITHUB_API;

pub fn lookup_repository_visibility(
    pat: &str,
    repository_id: i64,
    repository: &str,
) -> Result<RepositoryVisibility, HostError> {
    let mut transport = HttpsTransport::new(GITHUB_API)?;
    visibility_over(&mut transport, pat, repository_id, repository)
}

fn visibility_over(
    transport: &mut impl Transport,
    pat: &str,
    repository_id: i64,
    repository: &str,
) -> Result<RepositoryVisibility, HostError> {
    let (owner, name) = repository.split_once('/').ok_or(HostError::Identity)?;
    let target = RepositoryTarget {
        id: repository_id,
        owner,
        name,
        visibility: RepositoryVisibility::Private,
    };
    get_repository_identity(transport, target, pat)
        .map(|identity| RepositoryVisibility::from_private(identity.is_private()))
        .map_err(|error| match error {
            WorkflowRunError::InvalidRequest | WorkflowRunError::RepositoryMismatch => {
                HostError::Identity
            }
            _ => HostError::Endpoint,
        })
}

#[cfg(test)]
#[path = "repository_lookup/tests.rs"]
mod tests;
