// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use bollard::models::{ContainerConfig, ContainerInspectResponse, ImageConfig};

use super::super::super::{BootstrapContainerRole, VerifiedBootstrapContainerCreated};
use super::super::spec::{PairSpecContext, create_spec};
use super::verified_created;
use crate::error::HostError;
use crate::journal::BootstrapContainerCreateClaim;
use crate::launch::VerifiedWorkerImages;
use crate::worker::{ResourceBudget, WorkerIdentityNames};

pub(crate) struct CreatedProofFixture<'a> {
    pub(crate) images: &'a VerifiedWorkerImages,
    pub(crate) names: &'a WorkerIdentityNames,
    pub(crate) connection_id: &'a str,
    pub(crate) budget: ResourceBudget,
    pub(crate) dind_container_id: &'a str,
}

pub(crate) fn created_for_test(
    claim: &BootstrapContainerCreateClaim,
    container_id: &str,
    fixture: &CreatedProofFixture<'_>,
) -> Result<VerifiedBootstrapContainerCreated, HostError> {
    let network_mode = match claim.role() {
        BootstrapContainerRole::Dind => {
            format!("velnor-{}-private", fixture.names.remote_runner_name()?)
        }
        BootstrapContainerRole::Runner => format!("container:{}", fixture.dind_container_id),
    };
    let spec = create_spec(
        claim.role(),
        claim.container_name(),
        network_mode,
        fixture.images,
        &PairSpecContext {
            plan: claim.storage_plan(),
            names: fixture.names,
            connection_id: fixture.connection_id,
            budget: fixture.budget,
        },
    )?;
    let request = &spec.config;
    let inspected = ContainerInspectResponse {
        id: Some(container_id.to_owned()),
        name: Some(format!("/{}", claim.container_name())),
        image: request.image.clone(),
        host_config: request.host_config.clone(),
        config: Some(ContainerConfig {
            image: request.image.clone(),
            labels: request.labels.clone(),
            env: request.env.clone(),
            cmd: request.cmd.clone(),
            entrypoint: request.entrypoint.clone(),
            user: request.user.clone(),
            working_dir: request.working_dir.clone(),
            stdin_once: request.stdin_once,
            open_stdin: request.open_stdin,
            ..ContainerConfig::default()
        }),
        ..ContainerInspectResponse::default()
    };
    verified_created(
        &inspected,
        container_id,
        claim,
        &spec,
        &ImageConfig::default(),
    )
}
