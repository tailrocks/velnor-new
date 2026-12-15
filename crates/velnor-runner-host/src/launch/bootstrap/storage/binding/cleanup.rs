// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::super::ObservedStorageAttachment;
use super::ObservedContainerCgroup;
use crate::error::HostError;

pub(super) fn cleanup_binding_for_test(
    plan: &crate::journal::StorageProvisioningPlan,
    attachments: &[ObservedStorageAttachment],
    cgroups: &[ObservedContainerCgroup],
    guest_boot_id: &str,
) -> Result<velnor_resource_probe::cleanup_observer_wire::CleanupObserverBinding, HostError> {
    use velnor_resource_probe::cleanup_observer_wire::ProcessIdentity;
    let docker = attachment_for_test(
        attachments,
        crate::journal::StorageRole::EngineMetadata,
        crate::journal::StorageObserver::Probe,
        "/velnor/docker-root",
    )?;
    let process = |pid| ProcessIdentity {
        pid,
        start_ticks: 1,
        namespace_device: [0, 4],
        namespace_inode: u64::from(pid),
    };
    Ok(
        velnor_resource_probe::cleanup_observer_wire::CleanupObserverBinding {
            expected_guest_boot_id: guest_boot_id.to_owned(),
            metadata_job_facts_inode: Some(202),
            docker_root: docker_root_for_test(docker),
            daemon: process(1),
            runner: process(2),
            dind: process(3),
            cgroup_paths: [cgroups[0].path.clone(), cgroups[1].path.clone()],
            volume_mountpoints: cleanup_volumes_for_test(attachments)?,
            owned_tmpfs_devices: owned_tmpfs_devices_for_test(plan)?,
        },
    )
}

fn cleanup_volumes_for_test(
    attachments: &[ObservedStorageAttachment],
) -> Result<Vec<velnor_resource_probe::cleanup_observer_wire::CleanupVolume>, HostError> {
    use velnor_resource_probe::cleanup_observer_wire::CleanupVolume;
    [
        (
            crate::journal::StorageRole::SharedRun,
            crate::journal::StorageObserver::Runner,
            "/run",
        ),
        (
            crate::journal::StorageRole::RunnerHome,
            crate::journal::StorageObserver::Runner,
            "/home/runner",
        ),
        (
            crate::journal::StorageRole::RunnerWork,
            crate::journal::StorageObserver::Runner,
            "/home/runner/_work",
        ),
        (
            crate::journal::StorageRole::DindData,
            crate::journal::StorageObserver::Dind,
            "/var/lib/docker",
        ),
        (
            crate::journal::StorageRole::EngineMetadata,
            crate::journal::StorageObserver::Runner,
            "/opt/velnor/job-facts",
        ),
    ]
    .into_iter()
    .map(|(role, observer, target)| {
        let attachment = attachment_for_test(attachments, role, observer, target)?;
        Ok(CleanupVolume {
            role: role.as_str().to_owned(),
            mountpoint: format!("/volumes/{}", role.as_str()),
            mount_device: [attachment.device_major, attachment.device_minor],
            statx_device: [attachment.statx_device_major, attachment.statx_device_minor],
            inode: attachment.statx_inode,
        })
    })
    .collect()
}

fn owned_tmpfs_devices_for_test(
    plan: &crate::journal::StorageProvisioningPlan,
) -> Result<[[u32; 2]; 8], HostError> {
    plan.roles()
        .iter()
        .filter(|role| role.medium() == crate::journal::StorageMedium::Tmpfs)
        .enumerate()
        .map(|(index, _)| Ok([0, u32::try_from(index + 1).map_err(|_| HostError::Journal)?]))
        .collect::<Result<Vec<_>, HostError>>()?
        .try_into()
        .map_err(|_| HostError::Journal)
}

fn docker_root_for_test(
    docker: &ObservedStorageAttachment,
) -> velnor_resource_probe::cleanup_observer_wire::CleanupDockerRootIdentity {
    velnor_resource_probe::cleanup_observer_wire::CleanupDockerRootIdentity {
        target: docker.target.clone(),
        mount_id: docker.mount_id,
        statx_mount_id: docker.mount_id,
        mount_root: docker.mount_root.clone(),
        mount_device: [docker.device_major, docker.device_minor],
        statx_device: [docker.statx_device_major, docker.statx_device_minor],
        filesystem_type_magic: docker.fs_type_magic,
        filesystem_id: docker.filesystem_id,
        read_only: docker.read_only,
    }
}

fn attachment_for_test<'a>(
    attachments: &'a [ObservedStorageAttachment],
    role: crate::journal::StorageRole,
    observer: crate::journal::StorageObserver,
    target: &str,
) -> Result<&'a ObservedStorageAttachment, HostError> {
    attachments
        .iter()
        .find(|attachment| {
            attachment.role == role
                && attachment.observer == observer
                && attachment.target == target
        })
        .ok_or(HostError::Identity)
}
