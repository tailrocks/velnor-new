// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::super::{ObservedStorageAttachment, VerifiedRootBackingMapping};
use super::{ObservedContainerCgroup, ObservedStorageRole, VerifiedStorageResourceBinding};
use crate::error::HostError;

struct ObservedInventory {
    roles: Vec<ObservedStorageRole>,
    attachments: Vec<ObservedStorageAttachment>,
    root_backings: Vec<VerifiedRootBackingMapping>,
}

pub(crate) fn storage_resource_binding_for_test(
    plan: &crate::journal::StorageProvisioningPlan,
    budget: crate::worker::ResourceBudget,
    connection_id: &str,
    runner_container_id: &str,
    dind_container_id: &str,
    guest_boot_id: &str,
) -> Result<VerifiedStorageResourceBinding, HostError> {
    let inventory =
        observed_inventory_for_test(plan, connection_id, runner_container_id, dind_container_id)?;
    let cgroups = cgroups_for_test(plan, budget, runner_container_id, dind_container_id)?;
    let cleanup_observer_binding = super::cleanup::cleanup_binding_for_test(
        plan,
        &inventory.attachments,
        &cgroups,
        guest_boot_id,
    )?;
    let instance_binding_digest =
        binding_digest_for_test(plan, runner_container_id, dind_container_id, guest_boot_id);
    let binding = VerifiedStorageResourceBinding {
        reservation_id: plan.reservation_id(),
        operation_id: plan.operation_id(),
        engine_id: plan.engine_id().to_owned(),
        docker_root_digest: plan.docker_root_digest().to_owned(),
        sample_generation_id: plan.sample_generation_id().to_owned(),
        profile_generation_id: plan.profile_generation_id().to_owned(),
        profile_digest: plan.profile_digest().to_owned(),
        runner_container_id: runner_container_id.to_owned(),
        dind_container_id: dind_container_id.to_owned(),
        instance_binding_digest,
        roles: inventory.roles,
        attachments: inventory.attachments,
        cgroups,
        root_backings: inventory.root_backings,
        guest_boot_id: guest_boot_id.to_owned(),
        cleanup_observer_binding,
    };
    super::super::validation::validate_storage_resource_binding(&binding)?;
    Ok(binding)
}

fn observed_inventory_for_test(
    plan: &crate::journal::StorageProvisioningPlan,
    connection_id: &str,
    runner_container_id: &str,
    dind_container_id: &str,
) -> Result<ObservedInventory, HostError> {
    let roles = plan
        .roles()
        .iter()
        .enumerate()
        .map(|(index, planned)| observed_role_for_test(planned, index))
        .collect::<Result<Vec<_>, _>>()?;
    let mut attachments = Vec::new();
    for observed in &roles {
        for contract in observed.role().attachments() {
            attachments.push(observed_attachment_for_test(
                observed,
                contract,
                attachments.len(),
                runner_container_id,
                dind_container_id,
            ));
        }
    }
    let root_backings = [
        (crate::journal::StorageRole::RunnerRoot, runner_container_id),
        (crate::journal::StorageRole::DindRoot, dind_container_id),
    ]
    .into_iter()
    .map(|(role, container_id)| {
        root_backing_for_test(
            plan,
            &roles,
            &attachments,
            role,
            container_id,
            connection_id,
        )
    })
    .collect::<Result<Vec<_>, _>>()?;
    Ok(ObservedInventory {
        roles,
        attachments,
        root_backings,
    })
}

fn cgroups_for_test(
    plan: &crate::journal::StorageProvisioningPlan,
    budget: crate::worker::ResourceBudget,
    runner_container_id: &str,
    dind_container_id: &str,
) -> Result<Vec<ObservedContainerCgroup>, HostError> {
    let retained = plan.roles().iter().try_fold(0_u64, |sum, role| {
        sum.checked_add(role.retained_memory_bytes())
            .ok_or(HostError::Journal)
    })?;
    let shared = plan
        .roles()
        .iter()
        .filter(|role| {
            matches!(
                role.role(),
                crate::journal::StorageRole::RunnerHome
                    | crate::journal::StorageRole::RunnerWork
                    | crate::journal::StorageRole::SharedRun
            )
        })
        .try_fold(0_u64, |sum, role| {
            sum.checked_add(role.retained_memory_bytes())
                .ok_or(HostError::Journal)
        })?;
    let runner = budget.runner();
    let runner_memory = u64::try_from(runner.memory_bytes)
        .map_err(|_| HostError::Journal)?
        .checked_add(retained)
        .and_then(|value| value.checked_add(shared))
        .ok_or(HostError::Journal)?;
    let dind_memory = u64::try_from(budget.dind().memory_bytes).map_err(|_| HostError::Journal)?;
    Ok(vec![
        cgroup_for_test(
            crate::launch::BootstrapContainerRole::Runner,
            runner_container_id,
            runner_memory,
            runner.nano_cpus,
        ),
        cgroup_for_test(
            crate::launch::BootstrapContainerRole::Dind,
            dind_container_id,
            dind_memory,
            budget.dind().nano_cpus,
        ),
    ])
}

fn observed_role_for_test(
    planned: &crate::journal::StorageProvisioningRole,
    index: usize,
) -> Result<ObservedStorageRole, HostError> {
    let charge_bytes = planned.charge_bytes();
    let charge_inodes = planned.charge_inodes();
    let disk = planned.medium() == crate::journal::StorageMedium::Disk;
    let (total, free, available) = if disk {
        (
            charge_bytes.checked_mul(2).ok_or(HostError::Journal)?,
            charge_bytes,
            charge_bytes,
        )
    } else {
        (charge_bytes, charge_bytes, charge_bytes)
    };
    let inodes = if planned.inode_policy() == crate::journal::StorageInodePolicy::DynamicBtrfs {
        (Some(0), Some(0), Some(0))
    } else {
        (
            Some(charge_inodes),
            Some(charge_inodes),
            Some(charge_inodes),
        )
    };
    Ok(ObservedStorageRole {
        role: planned.role(),
        pool_id: planned.pool_id().to_owned(),
        filesystem_instance_digest: planned
            .planned_filesystem_instance_digest()
            .map_or_else(|| format!("{:064x}", index + 1), str::to_owned),
        medium: planned.medium(),
        filesystem_kind: planned.filesystem_kind(),
        total_bytes: total,
        free_bytes: free,
        available_bytes: available,
        inode_total: inodes.0,
        inode_free: inodes.1,
        inode_available: inodes.2,
        inode_policy: planned.inode_policy(),
        charge_bytes,
        charge_inodes,
        retained_memory_bytes: planned.retained_memory_bytes(),
        owned_usage_bytes: 0,
        owned_usage_inodes: 0,
    })
}

fn observed_attachment_for_test(
    role: &ObservedStorageRole,
    contract: &crate::journal::StorageAttachmentContract,
    index: usize,
    runner_container_id: &str,
    dind_container_id: &str,
) -> ObservedStorageAttachment {
    let container_id = match contract.observer {
        crate::journal::StorageObserver::Runner => Some(runner_container_id.to_owned()),
        crate::journal::StorageObserver::Dind => Some(dind_container_id.to_owned()),
        crate::journal::StorageObserver::Probe => None,
    };
    let tmpfs = role.medium == crate::journal::StorageMedium::Tmpfs;
    let device = if tmpfs {
        (0, role.role as u32 + 1)
    } else {
        (254, 1)
    };
    let mount_root = match contract.volume_subpath {
        Some(subpath) => format!(
            "/var/lib/docker/volumes/{}/_data/{subpath}",
            role.role.as_str()
        ),
        None if matches!(
            role.role,
            crate::journal::StorageRole::RunnerRoot | crate::journal::StorageRole::DindRoot
        ) =>
        {
            "/".to_owned()
        }
        None => format!("/var/lib/docker/volumes/{}/_data", role.role.as_str()),
    };
    let inode = match contract.volume_subpath {
        Some("runtime-identity") => 201,
        Some("job-facts") => 202,
        Some("source-proof/control") => 203,
        Some("source-proof/inbox") => 204,
        _ if role.role == crate::journal::StorageRole::SharedRun => 205,
        _ => 1_000 + index as u64,
    };
    ObservedStorageAttachment {
        role: contract.role,
        observer: contract.observer,
        container_id,
        target: contract.target.to_owned(),
        source_target: contract.source_target.map(str::to_owned),
        volume_subpath: contract.volume_subpath.map(str::to_owned),
        mount_root,
        read_only: contract.read_only,
        mount_id: index as u64 + 1,
        statx_inode: inode,
        device_major: device.0,
        device_minor: device.1,
        statx_device_major: device.0,
        statx_device_minor: device.1,
        fs_type_magic: if tmpfs { 0x0102_1994 } else { 0xef53 },
        filesystem_id: if tmpfs { 100 + role.role as u64 } else { 77 },
        filesystem_instance_digest: role.filesystem_instance_digest.clone(),
    }
}

fn root_backing_for_test(
    plan: &crate::journal::StorageProvisioningPlan,
    roles: &[ObservedStorageRole],
    attachments: &[ObservedStorageAttachment],
    role: crate::journal::StorageRole,
    container_id: &str,
    connection_id: &str,
) -> Result<VerifiedRootBackingMapping, HostError> {
    let attachment = attachments
        .iter()
        .find(|attachment| attachment.role == role && attachment.target == "/")
        .ok_or(HostError::Identity)?;
    let backing = roles
        .iter()
        .find(|observed| observed.role == role)
        .ok_or(HostError::Identity)?
        .filesystem_instance_digest
        .clone();
    let canonical_record = format!("{{\"role\":\"{}\"}}", role.as_str());
    let mapping_digest = mapping_digest_for_test(&canonical_record);
    Ok(VerifiedRootBackingMapping {
        reservation_id: plan.reservation_id(),
        operation_id: plan.operation_id(),
        connection_id: connection_id.to_owned(),
        engine_id: plan.engine_id().to_owned(),
        docker_root_digest: plan.docker_root_digest().to_owned(),
        sample_generation_id: plan.sample_generation_id().to_owned(),
        role,
        container_id: container_id.to_owned(),
        image_runtime_id: format!("sha256:{}", "2".repeat(64)),
        image_source_sha: "1".repeat(40),
        logical_mount_id: attachment.mount_id,
        logical_device: attachment.device(),
        logical_statx_device: attachment.statx_device(),
        logical_fs_type_magic: attachment.fs_type_magic,
        logical_filesystem_id: attachment.filesystem_id,
        logical_filesystem_instance_digest: attachment.filesystem_instance_digest.clone(),
        backing_filesystem_instance_digest: backing,
        canonical_record,
        mapping_digest,
    })
}

fn mapping_digest_for_test(record: &str) -> String {
    use sha2::{Digest as _, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(b"velnor-root-backing-map-v1\0");
    hasher.update(record.as_bytes());
    crate::digest_hex::lowercase_hex(&hasher.finalize())
}

fn binding_digest_for_test(
    plan: &crate::journal::StorageProvisioningPlan,
    runner_container_id: &str,
    dind_container_id: &str,
    guest_boot_id: &str,
) -> String {
    use sha2::{Digest as _, Sha256};
    let bytes = format!(
        "{}:{}:{}:{}:{}",
        plan.reservation_id(),
        plan.operation_id(),
        runner_container_id,
        dind_container_id,
        guest_boot_id
    );
    crate::digest_hex::lowercase_hex(&Sha256::digest(bytes.as_bytes()))
}

fn cgroup_for_test(
    role: crate::launch::BootstrapContainerRole,
    container_id: &str,
    memory_max_bytes: u64,
    nano_cpus: i64,
) -> ObservedContainerCgroup {
    ObservedContainerCgroup {
        role,
        container_id: container_id.to_owned(),
        path: match role {
            crate::launch::BootstrapContainerRole::Runner => "/docker/runner".to_owned(),
            crate::launch::BootstrapContainerRole::Dind => "/docker/dind".to_owned(),
        },
        memory_max_bytes: Some(memory_max_bytes),
        memory_current_bytes: 0,
        cpu_quota_micros: Some(u64::try_from(nano_cpus / 10_000).unwrap_or_default()),
        cpu_period_micros: 100_000,
        pids_max: Some(1_024),
    }
}
