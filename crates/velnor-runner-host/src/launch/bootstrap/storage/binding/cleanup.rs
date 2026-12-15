// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::super::{ObservedStorageAttachment, observation::MeasuredAttachment};
use crate::error::HostError;
use velnor_resource_probe::{
    cleanup_observer_wire::{CleanupObserverBinding, CleanupVolume},
    worker_binding::OwnedCgroupObservation,
};

pub(super) fn cleanup_binding_for_test(
    owned: &OwnedCgroupObservation,
    attachments: &[MeasuredAttachment],
    runner_container_id: &str,
    dind_container_id: &str,
) -> Result<CleanupObserverBinding, HostError> {
    let metadata_job_facts_inode = attachment_for_test(
        attachments,
        crate::journal::StorageRole::EngineMetadata,
        crate::journal::StorageObserver::Runner,
        "/opt/velnor/job-facts",
    )?
    .statx_inode;
    let volume_mountpoints = [
        crate::journal::StorageRole::SharedRun,
        crate::journal::StorageRole::RunnerHome,
        crate::journal::StorageRole::RunnerWork,
        crate::journal::StorageRole::DindData,
        crate::journal::StorageRole::EngineMetadata,
    ]
    .into_iter()
    .map(|role| {
        let (observer, target) = match role {
            crate::journal::StorageRole::SharedRun => {
                (crate::journal::StorageObserver::Runner, "/run")
            }
            crate::journal::StorageRole::RunnerHome => {
                (crate::journal::StorageObserver::Runner, "/home/runner")
            }
            crate::journal::StorageRole::RunnerWork => (
                crate::journal::StorageObserver::Runner,
                "/home/runner/_work",
            ),
            crate::journal::StorageRole::DindData => {
                (crate::journal::StorageObserver::Dind, "/var/lib/docker")
            }
            crate::journal::StorageRole::EngineMetadata => (
                crate::journal::StorageObserver::Runner,
                "/opt/velnor/job-facts",
            ),
            _ => return Err(HostError::Identity),
        };
        let attachment = attachment_for_test(attachments, role, observer, target)?;
        Ok(CleanupVolume {
            role: role.as_str().to_owned(),
            mountpoint: format!("/volumes/{}", role.as_str()),
            mount_device: attachment.device().into(),
            statx_device: attachment.statx_device().into(),
            inode: if role == crate::journal::StorageRole::EngineMetadata {
                owned.engine_metadata.statx_inode
            } else {
                attachment.statx_inode
            },
        })
    })
    .collect::<Result<Vec<_>, HostError>>()?;
    super::super::observation::assemble_cleanup_binding(
        owned,
        attachments,
        runner_container_id,
        dind_container_id,
        volume_mountpoints,
        Some(metadata_job_facts_inode),
    )
}

fn attachment_for_test<'a>(
    attachments: &'a [MeasuredAttachment],
    role: crate::journal::StorageRole,
    observer: crate::journal::StorageObserver,
    target: &str,
) -> Result<&'a ObservedStorageAttachment, HostError> {
    attachments
        .iter()
        .map(|attachment| &attachment.binding)
        .find(|attachment| {
            attachment.role == role
                && attachment.observer == observer
                && attachment.target == target
        })
        .ok_or(HostError::Identity)
}
