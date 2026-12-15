// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::HashMap;

use super::super::observation::{
    CleanupInputs, MeasuredAttachment, cleanup_binding_from_inspections,
};
use crate::{
    error::HostError,
    journal::{ConnectionJournal, StorageProvisioningPlan, StorageRole},
    launch::{
        SelectedEngineContext, VerifiedWorkerImages,
        bootstrap::containers::{VerifiedCreatedStorageObject, storage_object::tmpfs_options},
    },
    worker::storage_initialization::VerifiedStorageInitializationReady,
};
use bollard::models::{Volume, VolumeScopeEnum};
use velnor_resource_probe::{
    cleanup_observer_wire::CleanupObserverBinding, worker_binding::OwnedCgroupObservation,
};

pub(super) struct CleanupFixtureInput<'a> {
    pub(super) journal: &'a ConnectionJournal,
    pub(super) engine: &'a SelectedEngineContext,
    pub(super) images: &'a VerifiedWorkerImages,
    pub(super) plan: &'a StorageProvisioningPlan,
    pub(super) owned: &'a OwnedCgroupObservation,
    pub(super) attachments: &'a [MeasuredAttachment],
    pub(super) initialization: &'a VerifiedStorageInitializationReady,
    pub(super) objects: &'a [VerifiedCreatedStorageObject],
    pub(super) runner_container_id: &'a str,
    pub(super) dind_container_id: &'a str,
}

const VOLUME_ROLES: [StorageRole; 5] = [
    StorageRole::SharedRun,
    StorageRole::RunnerHome,
    StorageRole::RunnerWork,
    StorageRole::DindData,
    StorageRole::EngineMetadata,
];

pub(super) fn cleanup_binding_for_test(
    input: &CleanupFixtureInput<'_>,
) -> Result<CleanupObserverBinding, HostError> {
    let mut objects = Vec::with_capacity(VOLUME_ROLES.len());
    let mut inspected = Vec::with_capacity(VOLUME_ROLES.len());
    for role in VOLUME_ROLES {
        let object = input
            .objects
            .iter()
            .find(|object| object.role() == role)
            .ok_or(HostError::Ownership)?;
        inspected.push(volume_for(input, role, object)?);
        objects.push(object);
    }
    let metadata = objects.last().ok_or(HostError::Ownership)?;
    cleanup_binding_from_inspections(
        &CleanupInputs {
            journal: input.journal,
            engine: input.engine,
            images: input.images,
            plan: input.plan,
            owned: input.owned,
            attachments: input.attachments,
            initialization: input.initialization,
            runner_id: input.runner_container_id,
            dind_id: input.dind_container_id,
            reservation_id: metadata.reservation_id(),
            operation_id: metadata.operation_id(),
            metadata_name: metadata.docker_name(),
            metadata_id: metadata.docker_id(),
            objects,
        },
        &inspected,
    )
}

fn volume_for(
    input: &CleanupFixtureInput<'_>,
    role: StorageRole,
    object: &VerifiedCreatedStorageObject,
) -> Result<Volume, HostError> {
    let options = if role == StorageRole::EngineMetadata {
        HashMap::new()
    } else {
        let planned = input
            .plan
            .roles()
            .iter()
            .find(|row| row.role() == role)
            .ok_or(HostError::Identity)?;
        tmpfs_options(planned.charge_bytes(), planned.charge_inodes())?
    };
    Ok(Volume {
        name: object.docker_name().to_owned(),
        driver: "local".to_owned(),
        mountpoint: format!("/var/lib/docker/volumes/{}/_data", object.docker_name()),
        labels: HashMap::from([
            (
                "velnor.connection".to_owned(),
                input.journal.connection_id().as_str().to_owned(),
            ),
            (
                "velnor.reservation".to_owned(),
                input.plan.reservation_id().to_string(),
            ),
            (
                "velnor.operation".to_owned(),
                input.plan.operation_id().to_string(),
            ),
            ("velnor.role".to_owned(), role.as_str().to_owned()),
        ]),
        options,
        scope: Some(VolumeScopeEnum::LOCAL),
        ..Volume::default()
    })
}
