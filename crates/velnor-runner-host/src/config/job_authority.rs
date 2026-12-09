// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod digests;
mod host_config;
mod inventory_bridge;
mod rotation_gate;
mod schema_probe;

mod validate;

#[cfg(test)]
mod rotation_tests;

use std::collections::BTreeMap;

use crate::error::HostError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use velnor_model::JobAuthorityLimit as Limit;

use super::{ConnectionId, PullRequestRule, WorkflowEvent};
pub(crate) use digests::ContentDigests;
pub(crate) use schema_probe::{
    require_current_journal_policy, require_current_json_policy, require_current_toml_policies,
};
pub(crate) use validate::validate_policies;

pub(crate) struct JobAuthorityLookup<'a> {
    pub(crate) root_path: &'a str,
    pub(crate) workflow_path: &'a str,
    pub(crate) job_key: &'a str,
    pub(crate) event: WorkflowEvent,
    pub(crate) event_ref: &'a str,
    pub(crate) pull_request: Option<&'a PullRequestRule>,
}

const POLICY_SCHEMA: u32 = 2;
const MAX_POLICIES: usize = 32;
const MAX_WORKFLOWS: usize = Limit::Workflows.max();
const MAX_JOBS: usize = Limit::Jobs.max();
const MAX_CALLS: usize = Limit::Calls.max();
const MAX_CONTEXTS: usize = Limit::Contexts.max();
const MAX_REFS: usize = Limit::Refs.max();
const MAX_SECRETS: usize = Limit::Secrets.max();
const MAX_ENVIRONMENTS: usize = Limit::Environments.max();
const MAX_NEEDS: usize = Limit::Needs.max();
const MAX_TEXT_BYTES: usize = Limit::TextBytes.max();
const MAX_JOB_KEY_BYTES: usize = Limit::JobKeyBytes.max();
const MAX_ENVIRONMENT_BYTES: usize = Limit::EnvironmentBytes.max();
const MAX_POLICY_BYTES: usize = Limit::PolicyBytes.max();

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovedJobAuthorityPolicy {
    schema_version: u32,
    connection_id: ConnectionId,
    binding_sha256: String,
    generation: u64,
    policy_sha256: String,
    generator: GeneratorIdentity,
    workflows: Vec<ApprovedWorkflow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct GeneratorIdentity {
    source_sha: String,
    artifact_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ApprovedWorkflow {
    repository_id: i64,
    path: String,
    content_sha256: ContentDigests,
    calls: Vec<WorkflowCall>,
    jobs: Vec<ApprovedJobAuthorityEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
struct WorkflowCall {
    repository_id: i64,
    path: String,
    content_sha256: ContentDigests,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ApprovedJobAuthorityEntry {
    root_path: String,
    workflow_path: String,
    job_key: String,
    role: JobAuthorityRole,
    contexts: Vec<ApprovedEventContext>,
    permissions_declared: bool,
    permissions: BTreeMap<String, PermissionLevel>,
    secrets: Vec<String>,
    environments: Vec<String>,
    condition_sha256: Option<String>,
    concurrency: Option<ConcurrencyControl>,
    needs: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobAuthorityRole {
    Verification,
    TrustedPublication,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
struct ApprovedEventContext {
    event: WorkflowEvent,
    refs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pull_request: Option<PullRequestAdmission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, PartialOrd, Ord)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
enum PullRequestAdmission {
    SameRepository { base_branches: Vec<String> },
    Rules(Vec<PullRequestRule>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub(crate) enum PermissionLevel {
    None,
    Read,
    Write,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ConcurrencyControl {
    scope: ConcurrencyScope,
    group: String,
    cancel_in_progress: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ConcurrencyScope {
    Workflow,
    Job,
}

impl ApprovedJobAuthorityPolicy {
    pub(crate) fn validate_for(
        &self,
        connection: &super::RepositoryConnection,
    ) -> Result<(), HostError> {
        validate::validate_policy(self, connection)
    }

    #[cfg(feature = "local-mode")]
    pub(crate) fn validate_structure(&self, repository_id: i64) -> Result<(), HostError> {
        validate::validate_structure(self, repository_id)
    }

    #[cfg(all(test, feature = "local-mode"))]
    pub(crate) fn expected_policy_sha256(&self) -> Result<String, serde_json::Error> {
        serde_json::to_vec(&self.content()).map(|bytes| sha256(&bytes))
    }

    pub(crate) fn canonicalize(&mut self) {
        for workflow in &mut self.workflows {
            workflow.content_sha256.canonicalize();
            for call in &mut workflow.calls {
                call.content_sha256.canonicalize();
            }
            workflow.calls.sort();
            workflow.jobs.sort_by(|left, right| {
                (&left.root_path, &left.workflow_path, &left.job_key).cmp(&(
                    &right.root_path,
                    &right.workflow_path,
                    &right.job_key,
                ))
            });
            for job in &mut workflow.jobs {
                job.canonicalize();
            }
        }
        self.workflows.sort_by(|left, right| {
            (left.repository_id, &left.path).cmp(&(right.repository_id, &right.path))
        });
    }

    fn content(&self) -> PolicyContent<'_> {
        PolicyContent {
            schema_version: self.schema_version,
            connection_id: &self.connection_id,
            binding_sha256: &self.binding_sha256,
            generation: self.generation,
            generator: &self.generator,
            workflows: &self.workflows,
        }
    }

    pub(crate) fn connection_id(&self) -> &ConnectionId {
        &self.connection_id
    }

    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn binding_sha256(&self) -> &str {
        &self.binding_sha256
    }

    pub(crate) fn policy_sha256(&self) -> &str {
        &self.policy_sha256
    }

    pub(crate) fn canonical_json(&self) -> Result<Vec<u8>, HostError> {
        serde_json::to_vec(&self.content()).map_err(|_| HostError::Config)
    }

    pub(crate) fn workflow_content_sha256(
        &self,
        repository_id: i64,
        path: &str,
    ) -> Option<&ContentDigests> {
        self.workflows
            .iter()
            .find(|workflow| workflow.repository_id == repository_id && workflow.path == path)
            .map(|workflow| &workflow.content_sha256)
    }

    pub(crate) fn workflow_sources(&self) -> impl Iterator<Item = ApprovedWorkflowSource<'_>> {
        self.workflows.iter().map(ApprovedWorkflowSource)
    }

    pub(crate) fn entry(
        &self,
        lookup: &JobAuthorityLookup<'_>,
    ) -> Option<&ApprovedJobAuthorityEntry> {
        self.workflows
            .iter()
            .flat_map(|workflow| &workflow.jobs)
            .find(|entry| entry.matches(lookup))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ApprovedWorkflowSource<'a>(&'a ApprovedWorkflow);

impl<'a> ApprovedWorkflowSource<'a> {
    pub(crate) const fn repository_id(self) -> i64 {
        self.0.repository_id
    }

    pub(crate) fn path(self) -> &'a str {
        &self.0.path
    }

    pub(crate) fn content_sha256(self) -> &'a ContentDigests {
        &self.0.content_sha256
    }

    #[cfg(feature = "local-mode")]
    pub(crate) fn entry(
        self,
        lookup: &JobAuthorityLookup<'_>,
    ) -> Option<&'a ApprovedJobAuthorityEntry> {
        self.0.jobs.iter().find(|entry| entry.matches(lookup))
    }

    pub(crate) fn calls(&self) -> impl Iterator<Item = ApprovedWorkflowCall<'a>> + 'a {
        self.0.calls.iter().map(ApprovedWorkflowCall)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ApprovedWorkflowCall<'a>(&'a WorkflowCall);

impl<'a> ApprovedWorkflowCall<'a> {
    pub(crate) const fn repository_id(self) -> i64 {
        self.0.repository_id
    }

    pub(crate) fn path(self) -> &'a str {
        &self.0.path
    }

    pub(crate) fn content_sha256(self) -> &'a ContentDigests {
        &self.0.content_sha256
    }
}

impl ApprovedJobAuthorityEntry {
    fn matches(&self, lookup: &JobAuthorityLookup<'_>) -> bool {
        self.root_path == lookup.root_path
            && self.workflow_path == lookup.workflow_path
            && self.job_key == lookup.job_key
            && self.contexts.iter().any(|context| context.matches(lookup))
    }

    pub(crate) const fn role(&self) -> JobAuthorityRole {
        self.role
    }

    fn canonicalize(&mut self) {
        for context in &mut self.contexts {
            context.refs.sort();
            match &mut context.pull_request {
                Some(PullRequestAdmission::Rules(rules)) => rules.sort(),
                Some(PullRequestAdmission::SameRepository { base_branches }) => {
                    base_branches.sort();
                }
                None => {}
            }
        }
        self.contexts.sort();
        self.secrets.sort();
        self.environments.sort();
        self.needs.sort();
    }
}

impl ApprovedEventContext {
    fn matches(&self, lookup: &JobAuthorityLookup<'_>) -> bool {
        if self.event != lookup.event {
            return false;
        }
        if lookup.event == WorkflowEvent::PullRequest {
            return lookup.event_ref.is_empty()
                && lookup
                    .pull_request
                    .is_some_and(|actual| match &self.pull_request {
                        Some(PullRequestAdmission::SameRepository { base_branches }) => {
                            actual.head_repository_id == actual.base_repository_id
                                && (base_branches.is_empty()
                                    || base_branches.contains(&actual.base_branch))
                        }
                        Some(PullRequestAdmission::Rules(rules)) => rules.iter().any(|allowed| {
                            allowed.base_repository_id == actual.base_repository_id
                                && allowed.base_branch == actual.base_branch
                                && allowed.head_repository_id == actual.head_repository_id
                                && allowed.head_branch == actual.head_branch
                                && allowed
                                    .number
                                    .is_none_or(|number| actual.number == Some(number))
                        }),
                        None => false,
                    });
        }
        self.refs.iter().any(|allowed| allowed == lookup.event_ref)
    }
}

#[derive(Serialize)]
struct PolicyContent<'a> {
    schema_version: u32,
    connection_id: &'a ConnectionId,
    binding_sha256: &'a str,
    generation: u64,
    generator: &'a GeneratorIdentity,
    workflows: &'a [ApprovedWorkflow],
}

pub fn build_job_authority_policy_json(
    connection: &super::RepositoryConnection,
    inventory_json: &str,
    generator_source_sha: &str,
    generator_artifact_sha256: &str,
    generation: u64,
) -> Result<String, HostError> {
    inventory_bridge::policy_json_from_inventory(
        connection,
        inventory_json,
        generator_source_sha,
        generator_artifact_sha256,
        generation,
    )
}

fn sha256(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        output.push(char::from(HEX[usize::from(byte >> 4)]));
        output.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    output
}
