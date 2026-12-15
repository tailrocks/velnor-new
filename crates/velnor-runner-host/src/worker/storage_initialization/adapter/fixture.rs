// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::HashMap;

use bollard::models::{
    ContainerConfig, ContainerInspectResponse, ContainerState, ContainerStateStatusEnum,
    MountPoint, NetworkSettings,
};

use super::{verified_created, verified_removed, verified_started};
use crate::{
    error::HostError,
    journal::StorageInitializationClaim,
    worker::storage_initialization::{
        StorageInitializationImage, StorageInitializationLimits, VerifiedStorageInitializerCreated,
        VerifiedStorageInitializerRemoved, VerifiedStorageInitializerStarted, specification,
        verification::image_env_for_test,
    },
};

const UNSTARTED: &str = "0001-01-01T00:00:00Z";
const STARTED: &str = "2026-01-01T00:00:00Z";

pub(crate) struct InitializerFixture<'a> {
    pub(crate) image: &'a StorageInitializationImage,
    pub(crate) limits: StorageInitializationLimits,
}

pub(crate) fn created_for_test(
    claim: &StorageInitializationClaim,
    fixture: &InitializerFixture<'_>,
    container_id: &str,
) -> Result<VerifiedStorageInitializerCreated, HostError> {
    let inspected = inspection(claim, fixture, container_id, false)?;
    verified_created(&inspected, claim, container_id, &image_env_for_test())
}

pub(crate) fn started_for_test(
    claim: &StorageInitializationClaim,
    fixture: &InitializerFixture<'_>,
    container_id: &str,
) -> Result<VerifiedStorageInitializerStarted, HostError> {
    let inspected = inspection(claim, fixture, container_id, true)?;
    verified_started(&inspected, claim, container_id)
}

pub(crate) fn removed_for_test(
    claim: &StorageInitializationClaim,
    container_id: &str,
) -> Result<VerifiedStorageInitializerRemoved, HostError> {
    verified_removed(claim, container_id, None)
}

fn inspection(
    claim: &StorageInitializationClaim,
    fixture: &InitializerFixture<'_>,
    container_id: &str,
    started: bool,
) -> Result<ContainerInspectResponse, HostError> {
    let create = specification::specification(
        claim.operation_key(),
        claim.home_volume(),
        claim.work_volume(),
        claim.metadata_volume_name().ok_or(HostError::Identity)?,
        fixture.image,
        fixture.limits,
    )?;
    let request = &create.config;
    let host = request.host_config.clone().ok_or(HostError::Identity)?;
    let mounts = host
        .mounts
        .iter()
        .flatten()
        .map(|mount| MountPoint {
            typ: Some("volume".to_owned()),
            name: mount.source.clone(),
            destination: mount.target.clone(),
            rw: Some(!mount.read_only.unwrap_or(false)),
            ..MountPoint::default()
        })
        .collect();
    Ok(ContainerInspectResponse {
        id: Some(container_id.to_owned()),
        name: Some(format!("/{}", claim.helper_name())),
        image: request.image.clone(),
        state: Some(ContainerState {
            status: Some(if started {
                ContainerStateStatusEnum::RUNNING
            } else {
                ContainerStateStatusEnum::CREATED
            }),
            running: Some(started),
            started_at: Some(if started { STARTED } else { UNSTARTED }.to_owned()),
            ..ContainerState::default()
        }),
        config: Some(ContainerConfig {
            image: request.image.clone(),
            user: request.user.clone(),
            entrypoint: request.entrypoint.clone(),
            cmd: request.cmd.clone(),
            attach_stdin: request.attach_stdin,
            attach_stdout: request.attach_stdout,
            attach_stderr: request.attach_stderr,
            open_stdin: request.open_stdin,
            stdin_once: request.stdin_once,
            tty: request.tty,
            network_disabled: request.network_disabled,
            labels: request.labels.clone(),
            env: Some(request.env.clone().unwrap_or_else(image_env_for_test)),
            ..ContainerConfig::default()
        }),
        host_config: Some(host),
        mounts: Some(mounts),
        network_settings: Some(NetworkSettings {
            sandbox_id: Some(String::new()),
            sandbox_key: Some(String::new()),
            ports: Some(HashMap::new()),
            networks: Some(HashMap::new()),
        }),
        ..ContainerInspectResponse::default()
    })
}
