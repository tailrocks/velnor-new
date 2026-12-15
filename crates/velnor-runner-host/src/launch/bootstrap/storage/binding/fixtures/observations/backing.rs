// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::{error::HostError, launch::StartObservationWitness};
use velnor_resource_probe::worker_binding::{
    ProcessWitness, RootBackingDirectoryObservation, RootBackingKind, RootBackingObservation,
    SelfStorageObservation, WorkerRole,
};

pub(super) fn root_backing(
    role: WorkerRole,
    observation: &SelfStorageObservation,
    init: ProcessWitness,
    helper: ProcessWitness,
    witness: &StartObservationWitness,
) -> Result<RootBackingObservation, HostError> {
    let attachment = observation
        .attachments
        .iter()
        .find(|item| item.target == "/")
        .ok_or(HostError::Identity)?;
    let directory = |kind, path: String| RootBackingDirectoryObservation {
        kind,
        path,
        mount_root: witness.storage_mount().mount_root().to_owned(),
        mount_source: witness.storage_mount().mount_source().to_owned(),
        mount_filesystem_type: witness.storage_mount().filesystem_type_name().to_owned(),
        mount_read_only: true,
        mount_device_major: witness.storage_mount().device_major(),
        mount_device_minor: witness.storage_mount().device_minor(),
        statx_mount_id: witness.storage_mount().mount_id(),
        statx_device_major: witness.storage_mount().statx_device_major(),
        statx_device_minor: witness.storage_mount().statx_device_minor(),
        filesystem_type_magic: witness.storage_mount().filesystem_type_magic(),
        filesystem_id: witness.storage_mount().filesystem_id(),
        block_size: 4_096,
        total_bytes: 100_000_000_000,
        free_bytes: 50_000_000_000,
        available_bytes: 45_000_000_000,
        inode_total: 1_000_000,
        inode_free: 900_000,
        inode_available: 900_000,
    };
    let upperdir = format!("/var/lib/docker/overlay2/{}/diff", role_name(role));
    let workdir = format!("/var/lib/docker/overlay2/{}/work", role_name(role));
    let lower = "/var/lib/docker/overlay2/l/lower".to_owned();
    Ok(RootBackingObservation {
        role,
        container_id: observation.container_id.clone(),
        guest_boot_id: observation.guest_boot_id.clone(),
        init,
        helper,
        mount_source: "overlay".to_owned(),
        filesystem_type: "overlay".to_owned(),
        mount_id: attachment.mount_id,
        mount_device_major: attachment.mount_device_major,
        mount_device_minor: attachment.mount_device_minor,
        mount_root: attachment.mount_root.clone(),
        read_only: true,
        upperdir: upperdir.clone(),
        workdir: workdir.clone(),
        lowerdirs: vec![lower.clone()],
        directories: vec![
            directory(RootBackingKind::Lower, lower),
            directory(RootBackingKind::Upper, upperdir),
            directory(RootBackingKind::Work, workdir),
        ],
    })
}

fn role_name(role: WorkerRole) -> &'static str {
    match role {
        WorkerRole::Runner => "runner",
        WorkerRole::Dind => "dind",
    }
}
