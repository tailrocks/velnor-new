// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::{Deserialize, Serialize};
use std::ops::Deref;

use super::ExecutionSourceRequest;

mod validation;
mod verifier;

pub use validation::verify_persisted_execution_source_role;
pub(crate) use verifier::{
    PullClaim, SourceClaim, SourceFault, verify_live_source, verify_source_claim,
};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VerifiedWorkflowIdentity {
    repository_id: u64,
    path: String,
    commit_sha: String,
    tree_sha: String,
    blob_sha: String,
    content_sha256: String,
}

impl VerifiedWorkflowIdentity {
    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    pub(crate) fn content_sha256(&self) -> &str {
        &self.content_sha256
    }

    fn valid(&self) -> bool {
        self.repository_id > 0
            && super::valid_relative_path(&self.path)
            && super::valid_git_sha(&self.commit_sha)
            && super::valid_git_sha(&self.tree_sha)
            && super::valid_git_sha(&self.blob_sha)
            && super::valid_digest(&self.content_sha256)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PersistedExecutionSource {
    request: ExecutionSourceRequest,
    request_digest: String,
    tested_commit_sha: String,
    root_workflow_path: String,
    root_commit_sha: String,
    root_tree_sha: String,
    root_blob_sha: String,
    root_content_sha256: String,
    leaf_workflow_path: String,
    leaf_commit_sha: String,
    leaf_tree_sha: String,
    leaf_blob_sha: String,
    leaf_content_sha256: String,
    workflow_closure: Vec<VerifiedWorkflowIdentity>,
    pull_request_source: Option<PersistedPullRequestSource>,
    rest_job_id: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PersistedPullRequestSource {
    number: u64,
    base_repository_id: i64,
    base_repository_name: String,
    base_ref: String,
    base_sha: String,
    head_repository_id: i64,
    head_repository_name: String,
    head_ref: String,
    head_sha: String,
    merge_ref: String,
    merge_commit_sha: String,
}

pub(crate) struct AuthorizedExecutionSource {
    record: PersistedExecutionSource,
    channel_digest: String,
}

impl Deref for AuthorizedExecutionSource {
    type Target = PersistedExecutionSource;

    fn deref(&self) -> &Self::Target {
        &self.record
    }
}

impl AuthorizedExecutionSource {
    pub(crate) fn validate(&self) -> Result<(), crate::error::HostError> {
        self.record.validate()?;
        if !super::valid_digest(&self.channel_digest) {
            return Err(crate::error::HostError::Identity);
        }
        Ok(())
    }

    pub(crate) fn channel_digest(&self) -> &str {
        &self.channel_digest
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        request: ExecutionSourceRequest,
        channel: &crate::worker::execution_authorization::VerifiedProofChannelBinding,
    ) -> Result<Self, crate::error::HostError> {
        let identity = VerifiedWorkflowIdentity {
            repository_id: request.repository_id(),
            path: ".github/workflows/ci.yml".to_owned(),
            commit_sha: "1".repeat(40),
            tree_sha: "2".repeat(40),
            blob_sha: "3".repeat(40),
            content_sha256: "a".repeat(64),
        };
        let record = PersistedExecutionSource {
            request_digest: request.sha256()?,
            tested_commit_sha: request.tested_sha().to_owned(),
            root_workflow_path: identity.path.clone(),
            root_commit_sha: identity.commit_sha.clone(),
            root_tree_sha: identity.tree_sha.clone(),
            root_blob_sha: identity.blob_sha.clone(),
            root_content_sha256: identity.content_sha256.clone(),
            leaf_workflow_path: identity.path.clone(),
            leaf_commit_sha: identity.commit_sha.clone(),
            leaf_tree_sha: identity.tree_sha.clone(),
            leaf_blob_sha: identity.blob_sha.clone(),
            leaf_content_sha256: identity.content_sha256.clone(),
            workflow_closure: vec![identity],
            pull_request_source: None,
            rest_job_id: None,
            request,
        };
        let source = Self {
            record,
            channel_digest: channel.channel_digest().to_owned(),
        };
        source.validate()?;
        if source.matches_channel(channel) {
            Ok(source)
        } else {
            Err(crate::error::HostError::Identity)
        }
    }
}
