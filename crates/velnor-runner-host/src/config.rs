// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::{Deserialize, Serialize};

use crate::error::HostError;
use crate::worker::{ResourceBudget, ResourceBudgetConfig};

pub const MAX_HOST_TOML_BYTES: u64 = 1_048_576;

mod connection;
mod developer_images;
mod job_authority;
mod keychain_reference;
mod launch_mode;
mod platform;
mod registration;
mod release_read;
mod source_policy;

pub use connection::{ConnectionId, RepositoryConnection, ScaleSetSelector};
pub use developer_images::DeveloperImages;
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
pub use platform::RunnerPlatform;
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
    pub(crate) resources: Option<ResourceBudgetConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DockerConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,

    pub platform: String,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
}

impl DockerConfig {
    pub(crate) fn endpoint(&self) -> Result<&str, HostError> {
        self.endpoint.as_deref().ok_or(HostError::Config)
    }
}

const fn default_max_jobs() -> u32 {
    1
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
        if self.schema != 2 || self.host.max_jobs == 0 {
            return Err(HostError::Config);
        }
        validate_connections(&self.connections)?;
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

fn validate_docker(
    docker: &DockerConfig,
    resources: Option<&ResourceBudgetConfig>,
    max_jobs: u32,
    connections: &[RepositoryConnection],
    launch_mode: LaunchMode,
) -> Result<(), HostError> {
    let platform = RunnerPlatform::parse(&docker.platform).ok_or(HostError::Config)?;
    match launch_mode {
        LaunchMode::RustRunner
            if platform == RunnerPlatform::LinuxArm64
                && resources.is_none()
                && docker.context.is_none()
                && docker.endpoint.is_none() =>
        {
            Ok(())
        }
        LaunchMode::RustRunner => Err(HostError::Config),
        LaunchMode::OfficialRunner => {
            let (Some(resources), Some(context), Some(endpoint)) = (
                resources,
                docker.context.as_deref(),
                docker.endpoint.as_deref(),
            ) else {
                return Err(HostError::Config);
            };
            if context.is_empty() || !unix_endpoint(endpoint) {
                return Err(HostError::Config);
            }
            resources.validate()?.pair().docker_limits(max_jobs)?;
            if connections
                .iter()
                .all(|connection| platform.routes(&connection.scale_set))
            {
                Ok(())
            } else {
                Err(HostError::PlatformSelector)
            }
        }
    }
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

fn unix_endpoint(endpoint: &str) -> bool {
    endpoint.starts_with("unix://")
        && !endpoint
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
        && crate::docker_client::unix_socket_path(endpoint).is_ok()
}
