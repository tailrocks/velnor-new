// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::HostError;
use crate::journal::{
    StorageFilesystemKind, StorageInodePolicy, StorageMedium, StorageObserver, StorageRole,
};
use crate::launch::bootstrap::BootstrapContainerRole;
use velnor_resource_probe::cleanup_observer_wire::CleanupObserverBinding;

use super::{ObservedStorageAttachment, VerifiedRootBackingMapping};

pub(crate) struct ObservedStorageRole {
    pub(super) role: StorageRole,
    pub(super) pool_id: String,
    pub(super) filesystem_instance_digest: String,
    pub(super) medium: StorageMedium,
    pub(super) filesystem_kind: StorageFilesystemKind,
    pub(super) total_bytes: u64,
    pub(super) free_bytes: u64,
    pub(super) available_bytes: u64,
    pub(super) inode_total: Option<u64>,
    pub(super) inode_free: Option<u64>,
    pub(super) inode_available: Option<u64>,
    pub(super) inode_policy: StorageInodePolicy,
    pub(super) charge_bytes: u64,
    pub(super) charge_inodes: u64,
    pub(super) retained_memory_bytes: u64,
    pub(super) owned_usage_bytes: u64,
    pub(super) owned_usage_inodes: u64,
}

impl ObservedStorageRole {
    pub(crate) const fn role(&self) -> StorageRole {
        self.role
    }

    pub(crate) fn pool_id(&self) -> &str {
        &self.pool_id
    }

    pub(crate) fn filesystem_instance_digest(&self) -> &str {
        &self.filesystem_instance_digest
    }

    pub(crate) const fn medium(&self) -> StorageMedium {
        self.medium
    }

    pub(crate) const fn filesystem_kind(&self) -> StorageFilesystemKind {
        self.filesystem_kind
    }

    pub(crate) const fn byte_counts(&self) -> (u64, u64, u64) {
        (self.total_bytes, self.free_bytes, self.available_bytes)
    }

    pub(crate) const fn inode_counts(&self) -> (Option<u64>, Option<u64>, Option<u64>) {
        (self.inode_total, self.inode_free, self.inode_available)
    }

    pub(crate) const fn inode_policy(&self) -> StorageInodePolicy {
        self.inode_policy
    }

    pub(crate) const fn charges(&self) -> (u64, u64, u64) {
        (
            self.charge_bytes,
            self.charge_inodes,
            self.retained_memory_bytes,
        )
    }

    pub(crate) const fn owned_usage(&self) -> (u64, u64) {
        (self.owned_usage_bytes, self.owned_usage_inodes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedContainerCgroup {
    pub(super) role: BootstrapContainerRole,
    pub(super) container_id: String,
    pub(super) path: String,
    pub(super) memory_max_bytes: Option<u64>,
    pub(super) memory_current_bytes: u64,
    pub(super) cpu_quota_micros: Option<u64>,
    pub(super) cpu_period_micros: u64,
    pub(super) pids_max: Option<u64>,
}

impl ObservedContainerCgroup {
    #[must_use]
    pub const fn role(&self) -> BootstrapContainerRole {
        self.role
    }

    #[must_use]
    pub fn container_id(&self) -> &str {
        &self.container_id
    }

    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    #[must_use]
    pub const fn memory(&self) -> (Option<u64>, u64) {
        (self.memory_max_bytes, self.memory_current_bytes)
    }

    #[must_use]
    pub const fn cpu(&self) -> (Option<u64>, u64) {
        (self.cpu_quota_micros, self.cpu_period_micros)
    }

    #[must_use]
    pub const fn pids_max(&self) -> Option<u64> {
        self.pids_max
    }
}

pub(crate) struct VerifiedStorageResourceBinding {
    pub(super) reservation_id: i64,
    pub(super) operation_id: i64,
    pub(super) engine_id: String,
    pub(super) docker_root_digest: String,
    pub(super) sample_generation_id: String,
    pub(super) profile_generation_id: String,
    pub(super) profile_digest: String,
    pub(super) runner_container_id: String,
    pub(super) dind_container_id: String,
    pub(super) instance_binding_digest: String,
    pub(super) roles: Vec<ObservedStorageRole>,
    pub(super) attachments: Vec<ObservedStorageAttachment>,
    pub(super) cgroups: Vec<ObservedContainerCgroup>,
    pub(super) root_backings: Vec<VerifiedRootBackingMapping>,
    pub(super) guest_boot_id: String,
    pub(super) cleanup_observer_binding: CleanupObserverBinding,
}

impl VerifiedStorageResourceBinding {
    pub(crate) const fn reservation_id(&self) -> i64 {
        self.reservation_id
    }

    pub(crate) const fn operation_id(&self) -> i64 {
        self.operation_id
    }

    pub(crate) fn engine_id(&self) -> &str {
        &self.engine_id
    }

    pub(crate) fn docker_root_digest(&self) -> &str {
        &self.docker_root_digest
    }

    pub(crate) fn sample_generation_id(&self) -> &str {
        &self.sample_generation_id
    }

    pub(crate) fn profile_generation_id(&self) -> &str {
        &self.profile_generation_id
    }

    pub(crate) fn profile_digest(&self) -> &str {
        &self.profile_digest
    }

    pub(crate) fn runner_container_id(&self) -> &str {
        &self.runner_container_id
    }

    pub(crate) fn dind_container_id(&self) -> &str {
        &self.dind_container_id
    }

    pub(crate) fn instance_binding_digest(&self) -> &str {
        &self.instance_binding_digest
    }

    pub(crate) fn roles(&self) -> &[ObservedStorageRole] {
        &self.roles
    }

    pub(crate) fn attachments(&self) -> &[ObservedStorageAttachment] {
        &self.attachments
    }

    pub(crate) fn metadata_job_facts_inode(&self) -> Result<u64, HostError> {
        let runner = unique_attachment(
            self,
            StorageRole::EngineMetadata,
            StorageObserver::Runner,
            Some(self.runner_container_id.as_str()),
            "/opt/velnor/job-facts",
        )?;
        let dind = unique_attachment(
            self,
            StorageRole::EngineMetadata,
            StorageObserver::Dind,
            Some(self.dind_container_id.as_str()),
            "/opt/velnor/job-facts",
        )?;
        if runner.volume_subpath() != Some("job-facts")
            || dind.volume_subpath() != Some("job-facts")
            || !runner.read_only()
            || !dind.read_only()
            || runner.statx_inode() == 0
            || runner.statx_inode() != dind.statx_inode()
            || runner.filesystem_instance_digest() != dind.filesystem_instance_digest()
            || runner.mount_root() != dind.mount_root()
        {
            return Err(HostError::Identity);
        }
        Ok(runner.statx_inode())
    }

    pub(crate) fn cgroups(&self) -> &[ObservedContainerCgroup] {
        &self.cgroups
    }

    pub(crate) fn root_backings(&self) -> &[VerifiedRootBackingMapping] {
        &self.root_backings
    }

    pub(crate) fn cleanup_volume_root_attachment(
        &self,
        role: StorageRole,
    ) -> Result<&ObservedStorageAttachment, HostError> {
        let (observer, container_id, target) = match role {
            StorageRole::RunnerHome => (
                StorageObserver::Runner,
                Some(self.runner_container_id.as_str()),
                "/home/runner",
            ),
            StorageRole::RunnerWork => (
                StorageObserver::Runner,
                Some(self.runner_container_id.as_str()),
                "/home/runner/_work",
            ),
            StorageRole::DindData => (
                StorageObserver::Dind,
                Some(self.dind_container_id.as_str()),
                "/var/lib/docker",
            ),
            StorageRole::SharedRun => (
                StorageObserver::Runner,
                Some(self.runner_container_id.as_str()),
                "/run",
            ),
            StorageRole::EngineMetadata => (StorageObserver::Probe, None, "/velnor/docker-root"),
            _ => return Err(HostError::Identity),
        };
        let root = unique_attachment(self, role, observer, container_id, target)?;
        if root.volume_subpath().is_some() || root.statx_inode() == 0 {
            return Err(HostError::Identity);
        }
        if role == StorageRole::SharedRun {
            let dind = unique_attachment(
                self,
                role,
                StorageObserver::Dind,
                Some(self.dind_container_id.as_str()),
                target,
            )?;
            if root.source_target() != dind.source_target()
                || root.mount_root() != dind.mount_root()
                || root.device() != dind.device()
                || root.statx_device() != dind.statx_device()
                || root.statx_inode() != dind.statx_inode()
                || root.fs_type_magic() != dind.fs_type_magic()
                || root.filesystem_id() != dind.filesystem_id()
                || root.filesystem_instance_digest() != dind.filesystem_instance_digest()
            {
                return Err(HostError::Identity);
            }
        }
        Ok(root)
    }

    pub(crate) fn guest_boot_id(&self) -> &str {
        &self.guest_boot_id
    }

    pub(crate) fn cleanup_observer_binding(&self) -> &CleanupObserverBinding {
        &self.cleanup_observer_binding
    }
}

fn unique_attachment<'a>(
    binding: &'a VerifiedStorageResourceBinding,
    role: StorageRole,
    observer: StorageObserver,
    container_id: Option<&str>,
    target: &str,
) -> Result<&'a ObservedStorageAttachment, HostError> {
    let mut matches = binding.attachments.iter().filter(|attachment| {
        attachment.role() == role
            && attachment.observer() == observer
            && attachment.container_id() == container_id
            && attachment.target() == target
    });
    let attachment = matches.next().ok_or(HostError::Identity)?;
    if matches.next().is_some() {
        return Err(HostError::Identity);
    }
    Ok(attachment)
}

#[cfg(test)]
struct ObservedInventory {
    roles: Vec<ObservedStorageRole>,
    attachments: Vec<ObservedStorageAttachment>,
    root_backings: Vec<VerifiedRootBackingMapping>,
}

#[cfg(test)]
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
    let cleanup_observer_binding =
        cleanup_binding_for_test(plan, &inventory.attachments, &cgroups, guest_boot_id)?;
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
    super::validation::validate_storage_resource_binding(&binding)?;
    Ok(binding)
}

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
fn mapping_digest_for_test(record: &str) -> String {
    use sha2::{Digest as _, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(b"velnor-root-backing-map-v1\0");
    hasher.update(record.as_bytes());
    crate::digest_hex::lowercase_hex(&hasher.finalize())
}

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
fn cleanup_binding_for_test(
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

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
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
