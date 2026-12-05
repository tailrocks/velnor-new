// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::{Deserialize, Serialize};
use velnor_runner_github::workflow_run::RepositoryVisibility;

use crate::error::HostError;
use crate::worker::{ResourceBudget, ResourceBudgetConfig};

pub const MAX_HOST_TOML_BYTES: u64 = 1_048_576;

mod connection;
mod developer_images;
mod docker;
mod job_authority;
mod job_runtime;
mod keychain_reference;
mod launch_mode;
mod machine_disk;
mod platform;
mod registration;
mod release_read;
mod source_policy;

pub(crate) use connection::is_hosted_label;
pub use connection::{ConnectionId, RepositoryConnection, ScaleSetSelector};
pub use developer_images::DeveloperImages;
pub use docker::DockerConfig;
use docker::validate_docker;
pub(crate) use job_authority::require_current_journal_policy;
#[cfg(feature = "local-mode")]
pub(crate) use job_authority::require_current_json_policy;
pub(crate) use job_authority::{
    ApprovedJobAuthorityEntry, ApprovedWorkflowSource, JobAuthorityLookup,
};
pub use job_authority::{
    ApprovedJobAuthorityPolicy, JobAuthorityRole, build_job_authority_policy_json,
};
pub use keychain_reference::KeychainReference;
pub(crate) use keychain_reference::off_runtime;
pub use launch_mode::LaunchMode;
pub use machine_disk::MachineDisk;
pub(crate) use machine_disk::{DEFAULT_JOB_LIMIT_GIB, DEFAULT_ONE_JOB_CAP_GIB};
pub use platform::RunnerPlatform;
pub(crate) use registration::VerifiedRepository;
use release_read::{ReleaseReadConfig, validate_release_read};
pub use source_policy::{PullRequestRule, SourcePolicy, SourcePolicyMode, WorkflowEvent};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostConfig {
    pub schema: u32,

    connections: Vec<RepositoryConnection>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    job_authority_policies: Vec<ApprovedJobAuthorityPolicy>,

    #[serde(default)]
    release_read: Option<ReleaseReadConfig>,

    #[serde(default)]
    developer_images: Option<DeveloperImages>,

    pub host: HostLimits,

    pub docker: DockerConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostLimits {
    #[serde(default = "default_max_jobs")]
    pub max_jobs: u32,

    #[serde(default)]
    pub launch_mode: LaunchMode,

    #[serde(default)]
    pub machine_disk: MachineDisk,

    #[serde(default = "job_runtime::default_secs")]
    pub max_job_runtime_secs: u64,

    #[serde(default)]
    pub(crate) resources: Option<ResourceBudgetConfig>,
}

const fn default_max_jobs() -> u32 {
    1
}

impl HostLimits {
    #[must_use]
    pub fn machine_disk_cap_gib(&self) -> Option<u64> {
        self.machine_disk.cap_gib(u64::from(self.max_jobs))
    }
}

impl HostConfig {
    pub fn parse(text: &str) -> Result<Self, HostError> {
        let config = Self::parse_draft(text)?;
        config.require_policies()?;
        Ok(config)
    }

    pub fn parse_draft(text: &str) -> Result<Self, HostError> {
        job_authority::require_current_toml_policies(text)?;
        let mut config: Self = toml::from_str(text).map_err(|_| HostError::Config)?;
        for connection in &mut config.connections {
            connection.canonicalize()?;
        }
        for policy in &mut config.job_authority_policies {
            policy.canonicalize();
        }
        config
            .job_authority_policies
            .sort_by(|left, right| left.connection_id().cmp(right.connection_id()));
        config.validate()?;
        Ok(config)
    }

    fn require_policies(&self) -> Result<(), HostError> {
        let uncovered = self.host.launch_mode == LaunchMode::RustRunner
            && self.connections.iter().any(|connection| {
                !self
                    .job_authority_policies
                    .iter()
                    .any(|policy| policy.connection_id() == &connection.connection_id)
            });
        if uncovered {
            Err(HostError::Config)
        } else {
            Ok(())
        }
    }

    pub(crate) fn validate(&self) -> Result<(), HostError> {
        let disk_unsound = self.host.launch_mode == LaunchMode::RustRunner
            && self.host.machine_disk_cap_gib().is_none();
        if self.schema != 2
            || self.host.max_jobs == 0
            || !job_runtime::is_valid(self.host.max_job_runtime_secs)
            || disk_unsound
        {
            return Err(HostError::Config);
        }
        validate_connections(&self.connections)?;
        self.validate_public_repositories()?;
        job_authority::validate_policies(&self.job_authority_policies, &self.connections)?;
        validate_release_read(
            self.release_read.as_ref(),
            self.connections
                .iter()
                .map(|connection| &connection.credential_ref),
        )?;
        developer_images::validate_developer_images(
            self.developer_images.as_ref(),
            self.release_read.is_some(),
            crate::compile_identity::compiled_release_identity().is_some(),
        )?;
        validate_docker(
            &self.docker,
            self.host.resources.as_ref(),
            self.host.max_jobs,
            &self.connections,
            self.host.launch_mode,
        )
    }

    fn validate_public_repositories(&self) -> Result<(), HostError> {
        let admitted = self.host.launch_mode == LaunchMode::RustRunner;
        for connection in &self.connections {
            if !connection.repository_visibility.is_private()
                && (!admitted || connection.source_policy.mode != SourcePolicyMode::Repository)
            {
                return Err(HostError::PublicRepositoryNotAdmitted);
            }
        }
        Ok(())
    }

    #[must_use]
    pub(crate) fn without_connections(&self) -> Self {
        Self {
            connections: Vec::new(),
            job_authority_policies: Vec::new(),
            ..self.clone()
        }
    }

    #[must_use]
    pub fn developer_images(&self) -> Option<&DeveloperImages> {
        self.developer_images.as_ref()
    }

    pub fn resource_budget(&self) -> Result<ResourceBudget, HostError> {
        self.host
            .resources
            .as_ref()
            .ok_or(HostError::Config)?
            .validate()
    }

    #[must_use]
    pub fn same_resources(&self, other: &Self) -> bool {
        self.host.resources == other.host.resources
    }

    #[must_use]
    pub fn connections(&self) -> &[RepositoryConnection] {
        &self.connections
    }

    #[must_use]
    pub fn release_read_credential_ref(&self) -> Option<&KeychainReference> {
        self.release_read
            .as_ref()
            .map(ReleaseReadConfig::credential_ref)
    }

    pub fn set_release_read_credential_ref(
        &mut self,
        credential_ref: KeychainReference,
    ) -> Result<(), HostError> {
        let previous = self.release_read.clone();
        self.release_read = Some(ReleaseReadConfig::new(credential_ref));
        if let Err(error) = self.validate() {
            self.release_read = previous;
            return Err(error);
        }
        Ok(())
    }

    #[must_use]
    pub(crate) const fn max_jobs(&self) -> u32 {
        self.host.max_jobs
    }

    #[must_use]
    pub(crate) const fn docker(&self) -> &DockerConfig {
        &self.docker
    }

    #[must_use]
    pub fn connection(&self, id: &ConnectionId) -> Option<&RepositoryConnection> {
        self.connections
            .iter()
            .find(|connection| &connection.connection_id == id)
    }

    pub(crate) fn validated_job_authority_policy(
        &self,
        id: &ConnectionId,
    ) -> Result<Option<&ApprovedJobAuthorityPolicy>, HostError> {
        self.validate()?;
        Ok(self
            .job_authority_policies
            .iter()
            .find(|policy| policy.connection_id() == id))
    }

    pub fn add_connection(
        &mut self,
        mut connection: RepositoryConnection,
    ) -> Result<(), HostError> {
        self.validate()?;
        connection.canonicalize()?;
        let previous_len = self.connections.len();
        self.connections.push(connection);
        if let Err(error) = self.validate() {
            self.connections.truncate(previous_len);
            return Err(error);
        }
        Ok(())
    }

    pub fn replace_connection_visibility(
        &mut self,
        id: &ConnectionId,
        visibility: RepositoryVisibility,
    ) -> Result<(), HostError> {
        let connection = self
            .connections
            .iter_mut()
            .find(|connection| &connection.connection_id == id)
            .ok_or(HostError::Config)?;
        let previous = std::mem::replace(&mut connection.repository_visibility, visibility);
        if let Err(error) = self.validate() {
            if let Some(connection) = self
                .connections
                .iter_mut()
                .find(|connection| &connection.connection_id == id)
            {
                connection.repository_visibility = previous;
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn to_toml(&self) -> Result<String, HostError> {
        self.validate()?;
        self.require_policies()?;
        let document = HostToml {
            schema: self.schema,
            connections: &self.connections,
            job_authority_policies: &self.job_authority_policies,
            release_read: self.release_read.as_ref(),
            developer_images: self.developer_images.as_ref(),
            host: HostTomlLimits {
                max_jobs: self.host.max_jobs,
                launch_mode: self.host.launch_mode,
                machine_disk: self.host.machine_disk,
                max_job_runtime_secs: (self.host.max_job_runtime_secs
                    != job_runtime::DEFAULT_MAX_JOB_RUNTIME_SECS)
                    .then_some(self.host.max_job_runtime_secs),
                resources: self
                    .host
                    .resources
                    .as_ref()
                    .map(|resources| HostTomlResources {
                        runner_cpu_millicores: resources.runner_cpu_millicores,
                        runner_memory_bytes: resources.runner_memory_bytes,
                        dind_cpu_millicores: resources.dind_cpu_millicores,
                        dind_memory_bytes: resources.dind_memory_bytes,
                        operational_memory_reserve_bytes: resources
                            .operational_memory_reserve_bytes,
                    }),
            },
            docker: &self.docker,
        };
        toml::to_string(&document).map_err(|_| HostError::Config)
    }
}

#[derive(Serialize)]
struct HostToml<'a> {
    schema: u32,
    connections: &'a [RepositoryConnection],
    job_authority_policies: &'a [ApprovedJobAuthorityPolicy],
    #[serde(skip_serializing_if = "Option::is_none")]
    release_read: Option<&'a ReleaseReadConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    developer_images: Option<&'a DeveloperImages>,
    host: HostTomlLimits,
    docker: &'a DockerConfig,
}

#[derive(Serialize)]
struct HostTomlLimits {
    max_jobs: u32,
    launch_mode: LaunchMode,
    #[serde(skip_serializing_if = "MachineDisk::is_default")]
    machine_disk: MachineDisk,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_job_runtime_secs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    resources: Option<HostTomlResources>,
}

#[derive(Serialize)]
struct HostTomlResources {
    runner_cpu_millicores: u64,
    runner_memory_bytes: u64,
    dind_cpu_millicores: u64,
    dind_memory_bytes: u64,
    operational_memory_reserve_bytes: u64,
}

fn validate_connections(connections: &[RepositoryConnection]) -> Result<(), HostError> {
    let mut ids = std::collections::HashSet::new();
    let mut repository_ids = std::collections::HashSet::new();
    let mut repositories = std::collections::HashSet::new();
    let mut credential_refs = std::collections::HashSet::new();
    let mut scale_set_names = std::collections::HashSet::new();
    for connection in connections {
        connection.validate()?;
        if !ids.insert(connection.connection_id.clone())
            || !repository_ids.insert(connection.repository_id)
            || !repositories.insert(connection.repository.to_ascii_lowercase())
            || !credential_refs.insert(connection.credential_ref.clone())
            || !scale_set_names.insert(connection.scale_set.name().to_owned())
        {
            return Err(HostError::Config);
        }
    }
    for connection in connections {
        if connections.iter().any(|other| {
            other.connection_id != connection.connection_id
                && other
                    .scale_set
                    .labels()
                    .iter()
                    .any(|label| label == connection.scale_set.name())
        }) {
            return Err(HostError::Config);
        }
    }
    Ok(())
}
