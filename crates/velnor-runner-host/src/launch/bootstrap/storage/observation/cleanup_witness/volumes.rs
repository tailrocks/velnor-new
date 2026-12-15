// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Instant;

use bollard::{Docker, errors::Error as DockerError, models::Volume};
use velnor_resource_probe::{
    cleanup_observer_wire::{CleanupObserverBinding, CleanupVolume, validate_binding},
    worker_binding::{OwnedCgroupObservation, WorkerRole},
};

use crate::{
    error::HostError,
    journal::{ConnectionJournal, StorageProvisioningPlan, StorageRole},
    launch::{
        SelectedEngineContext, VerifiedWorkerImages,
        bootstrap::{PreparedAcquiredBootstrap, containers::VerifiedCreatedStorageObject},
    },
    worker::storage_initialization::VerifiedStorageInitializationReady,
};

use super::{container_witness, docker_root_identity, process_identity, verify_engine, within};

mod volume_identity;
use volume_identity::{
    object_for_role, tmpfs_devices, validate_object_identity, verify_volume, volume_identity,
};

pub(super) const VOLUME_ROLES: [StorageRole; 5] = [
    StorageRole::SharedRun,
    StorageRole::RunnerHome,
    StorageRole::RunnerWork,
    StorageRole::DindData,
    StorageRole::EngineMetadata,
];

pub(in crate::launch::bootstrap::storage::observation) struct CleanupObservationContext<'a> {
    pub(in crate::launch::bootstrap::storage::observation) docker: &'a Docker,
    pub(in crate::launch::bootstrap::storage::observation) journal: &'a ConnectionJournal,
    pub(in crate::launch::bootstrap::storage::observation) engine: &'a SelectedEngineContext,
    pub(in crate::launch::bootstrap::storage::observation) images: &'a VerifiedWorkerImages,
    pub(in crate::launch::bootstrap::storage::observation) prepared: &'a PreparedAcquiredBootstrap,
    pub(in crate::launch::bootstrap::storage::observation) initialization:
        &'a VerifiedStorageInitializationReady,
}

pub(in crate::launch::bootstrap::storage::observation) async fn capture_cleanup_binding(
    context: &CleanupObservationContext<'_>,
    runner_id: &str,
    dind_id: &str,
    plan: &StorageProvisioningPlan,
    owned: &OwnedCgroupObservation,
    attachments: &[super::super::worker::MeasuredAttachment],
    deadline: Instant,
) -> Result<CleanupObserverBinding, HostError> {
    let docker = context.docker;
    let engine = context.engine;
    let prepared = context.prepared;
    let mut objects = Vec::with_capacity(VOLUME_ROLES.len());
    for role in VOLUME_ROLES {
        objects.push(object_for_role(prepared, role)?);
    }
    let inputs = CleanupInputs {
        journal: context.journal,
        engine,
        images: context.images,
        plan,
        owned,
        attachments,
        initialization: context.initialization,
        runner_id,
        dind_id,
        reservation_id: prepared.acquired().reservation_id(),
        operation_id: prepared.acquired().intent_id(),
        metadata_name: prepared.metadata().docker_name(),
        metadata_id: prepared.metadata().docker_id(),
        objects,
    };
    validate_inputs(&inputs)?;

    within(deadline, verify_engine(docker, engine, deadline)).await??;
    within(deadline, context.images.verify_for_engine(docker, engine)).await??;
    let mut inspected = Vec::with_capacity(VOLUME_ROLES.len());
    for object in &inputs.objects {
        inspected.push(
            within(deadline, docker.inspect_volume(object.docker_name()))
                .await?
                .map_err(|error| match error {
                    DockerError::DockerResponseServerError {
                        status_code: 404, ..
                    } => HostError::Ownership,
                    _ => HostError::Docker,
                })?,
        );
    }
    within(deadline, verify_engine(docker, engine, deadline)).await??;
    cleanup_binding_from_inspections(&inputs, &inspected)
}

pub(crate) struct CleanupInputs<'a> {
    pub(crate) journal: &'a ConnectionJournal,
    pub(crate) engine: &'a SelectedEngineContext,
    pub(crate) images: &'a VerifiedWorkerImages,
    pub(crate) plan: &'a StorageProvisioningPlan,
    pub(crate) owned: &'a OwnedCgroupObservation,
    pub(crate) attachments: &'a [super::super::worker::MeasuredAttachment],
    pub(crate) initialization: &'a VerifiedStorageInitializationReady,
    pub(crate) runner_id: &'a str,
    pub(crate) dind_id: &'a str,
    pub(crate) reservation_id: i64,
    pub(crate) operation_id: i64,
    pub(crate) metadata_name: &'a str,
    pub(crate) metadata_id: &'a str,
    pub(crate) objects: Vec<&'a VerifiedCreatedStorageObject>,
}

fn validate_inputs(inputs: &CleanupInputs<'_>) -> Result<(), HostError> {
    let (owned, plan, initialization) = (inputs.owned, inputs.plan, inputs.initialization);
    if owned.guest_boot_id.is_empty()
        || owned.daemon.host_pid == 0
        || owned.containers.len() != 2
        || inputs.objects.len() != VOLUME_ROLES.len()
        || !inputs.engine.matches_images(inputs.images)
        || plan.reservation_id() != inputs.reservation_id
        || plan.operation_id() != inputs.operation_id
        || initialization.reservation_id() != plan.reservation_id()
        || initialization.operation_id() != plan.operation_id()
        || initialization.engine_id() != inputs.engine.engine_id()
        || initialization.docker_root_digest() != inputs.engine.docker_root_digest()
        || initialization.metadata_volume_name() != inputs.metadata_name
        || initialization.metadata_volume_id() != inputs.metadata_id
    {
        return Err(HostError::Identity);
    }
    Ok(())
}

pub(crate) fn cleanup_binding_from_inspections(
    inputs: &CleanupInputs<'_>,
    inspected: &[Volume],
) -> Result<CleanupObserverBinding, HostError> {
    validate_inputs(inputs)?;
    if inspected.len() != VOLUME_ROLES.len() {
        return Err(HostError::Identity);
    }
    let mut volumes = Vec::with_capacity(VOLUME_ROLES.len());
    for ((role, object), volume) in VOLUME_ROLES.into_iter().zip(&inputs.objects).zip(inspected) {
        validate_object_identity(object, inputs.plan, inputs.engine)?;
        verify_volume(
            volume,
            object.docker_name(),
            role,
            inputs.journal,
            inputs.plan,
        )?;
        let mountpoint = volume.mountpoint.clone();
        if mountpoint.is_empty() || mountpoint != mountpoint.trim() {
            return Err(HostError::Identity);
        }
        let identity = volume_identity(
            inputs.attachments,
            role,
            inputs.runner_id,
            inputs.dind_id,
            inputs.initialization,
        )?;
        volumes.push(CleanupVolume {
            role: role.as_str().to_owned(),
            mountpoint,
            mount_device: identity.mount_device,
            statx_device: identity.statx_device,
            inode: identity.inode,
        });
    }
    let job_facts_inode = inputs
        .plan
        .roles()
        .iter()
        .any(|role| role.role() == StorageRole::EngineMetadata)
        .then(|| inputs.initialization.job_facts().inode());
    assemble_cleanup_binding(
        inputs.owned,
        inputs.attachments,
        inputs.runner_id,
        inputs.dind_id,
        volumes,
        job_facts_inode,
    )
}

fn assemble_cleanup_binding(
    owned: &OwnedCgroupObservation,
    attachments: &[super::super::worker::MeasuredAttachment],
    runner_id: &str,
    dind_id: &str,
    volume_mountpoints: Vec<CleanupVolume>,
    metadata_job_facts_inode: Option<u64>,
) -> Result<CleanupObserverBinding, HostError> {
    let runner = container_witness(owned, WorkerRole::Runner)?;
    let dind = container_witness(owned, WorkerRole::Dind)?;
    let binding = CleanupObserverBinding {
        expected_guest_boot_id: owned.guest_boot_id.clone(),
        metadata_job_facts_inode,
        docker_root: docker_root_identity(owned)?,
        daemon: process_identity(&owned.daemon)?,
        runner: process_identity(&runner.init)?,
        dind: process_identity(&dind.init)?,
        cgroup_paths: [
            runner.init.cgroup_path.clone(),
            dind.init.cgroup_path.clone(),
        ],
        volume_mountpoints,
        owned_tmpfs_devices: tmpfs_devices(attachments, runner_id, dind_id)?,
    };
    validate_binding(&binding).map_err(|_| HostError::Identity)?;
    Ok(binding)
}
