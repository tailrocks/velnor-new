// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::{Deserialize, Serialize};

use super::{LaunchMode, RepositoryConnection, RunnerPlatform};
use crate::error::HostError;
use crate::worker::ResourceBudgetConfig;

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

pub(super) fn validate_docker(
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

fn unix_endpoint(endpoint: &str) -> bool {
    endpoint.starts_with("unix://")
        && !endpoint
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
        && crate::docker_client::unix_socket_path(endpoint).is_ok()
}
