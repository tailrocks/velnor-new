// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod backing;
use backing::root_backing;

use crate::{
    error::HostError,
    journal::{
        StorageAttachmentContract, StorageInodePolicy, StorageMedium, StorageObserver,
        StorageProvisioningPlan, StorageProvisioningRole, StorageRole,
    },
    launch::StartObservationWitness,
    worker::ResourceBudget,
};
use velnor_resource_probe::{
    InodePolicy,
    worker_binding::{
        AttachmentRole, CgroupNodeObservation, DockerRootObjectIdentity, OwnedCgroupObservation,
        OwnedContainerCgroupObservation, ProcessWitness, SelfLeafLimits, SelfStorageObservation,
        StorageAttachmentObservation, WorkerRole,
    },
};

pub(super) fn self_storage(
    plan: &StorageProvisioningPlan,
    budget: ResourceBudget,
    witness: &StartObservationWitness,
    role: WorkerRole,
    container_id: &str,
) -> Result<SelfStorageObservation, HostError> {
    let observer = match role {
        WorkerRole::Runner => StorageObserver::Runner,
        WorkerRole::Dind => StorageObserver::Dind,
    };
    let container = match role {
        WorkerRole::Runner => budget.runner(),
        WorkerRole::Dind => budget.dind(),
    };
    let mut attachments = Vec::new();
    for planned in plan.roles() {
        for contract in planned
            .role()
            .attachments()
            .iter()
            .filter(|item| item.observer == observer)
        {
            attachments.push(attachment(planned, contract, attachments.len())?);
        }
    }
    let cgroup_path = format!("/docker/{}", role_name(role));
    Ok(SelfStorageObservation {
        wire_mode: "self_storage".to_owned(),
        schema_version: 2,
        operation_id: format!("{:032x}", usize::from(role == WorkerRole::Dind) + 1),
        container_id: container_id.to_owned(),
        role,
        helper_protocol_version: 3,
        helper_source_revision: "1".repeat(40),
        guest_boot_id: witness.storage_mount().guest_boot_id().to_owned(),
        process_pid: 20,
        process_start_ticks: 100,
        init_start_ticks: 90,
        mount_namespace_id: 4002,
        mount_namespace_device_major: 0,
        mount_namespace_device_minor: 4,
        cgroup_namespace_id: 5002,
        cgroup_path_in_self_namespace: "/".to_owned(),
        self_leaf_limits: SelfLeafLimits {
            cgroup_path: cgroup_path.clone(),
            memory_max_bytes: Some(memory(plan, budget, role)?),
            memory_current_bytes: 1_048_576,
            swap_max_bytes: Some(memory(plan, budget, role)?),
            swap_current_bytes: 0,
            cpu_quota_micros: Some(quota(container.nano_cpus)?),
            cpu_period_micros: 100_000,
            cpuset_cpus: vec![0, 1],
            pids_max: Some(512),
            pids_current: 8,
        },
        attachments,
    })
}

pub(super) fn owned_cgroups(
    plan: &StorageProvisioningPlan,
    budget: ResourceBudget,
    witness: &StartObservationWitness,
    runner: &SelfStorageObservation,
    dind: &SelfStorageObservation,
    runner_container_id: &str,
    dind_container_id: &str,
) -> Result<OwnedCgroupObservation, HostError> {
    let [shared, runner_leaf, dind_leaf] = hierarchy(plan, budget)?;
    let runner_init = process(20, 90, "/docker/runner");
    let runner_helper = process(21, 100, "/docker/runner");
    let dind_init = process(30, 90, "/docker/dind");
    let dind_helper = process(31, 100, "/docker/dind");
    let metadata_plan = plan
        .roles()
        .iter()
        .find(|role| role.role() == StorageRole::EngineMetadata)
        .ok_or(HostError::Identity)?;
    let metadata_contract = metadata_plan
        .role()
        .attachments()
        .iter()
        .find(|contract| contract.observer == StorageObserver::Probe)
        .ok_or(HostError::Identity)?;
    Ok(OwnedCgroupObservation {
        wire_mode: "owned_cgroups".to_owned(),
        schema_version: OwnedCgroupObservation::SCHEMA_VERSION,
        operation_id: "b".repeat(32),
        guest_boot_id: witness.storage_mount().guest_boot_id().to_owned(),
        engine_metadata: attachment(metadata_plan, metadata_contract, 90)?,
        docker_root_object: DockerRootObjectIdentity {
            mount_id: 30,
            device_major: witness.storage_mount().device_major(),
            device_minor: witness.storage_mount().device_minor(),
            inode: 1,
            filesystem_type_magic: witness.storage_mount().filesystem_type_magic(),
            filesystem_id: witness.storage_mount().filesystem_id(),
        },
        daemon: process(10, 80, "/docker"),
        containers: vec![
            OwnedContainerCgroupObservation {
                role: WorkerRole::Runner,
                container_id: runner_container_id.to_owned(),
                init: runner_init.clone(),
                helper: runner_helper.clone(),
                hierarchy: vec![shared.clone(), runner_leaf],
            },
            OwnedContainerCgroupObservation {
                role: WorkerRole::Dind,
                container_id: dind_container_id.to_owned(),
                init: dind_init.clone(),
                helper: dind_helper.clone(),
                hierarchy: vec![shared, dind_leaf],
            },
        ],
        root_backings: vec![
            root_backing(
                WorkerRole::Runner,
                runner,
                runner_init,
                runner_helper,
                witness,
            )?,
            root_backing(WorkerRole::Dind, dind, dind_init, dind_helper, witness)?,
        ],
    })
}

fn hierarchy(
    plan: &StorageProvisioningPlan,
    budget: ResourceBudget,
) -> Result<[CgroupNodeObservation; 3], HostError> {
    let runner_memory = memory(plan, budget, WorkerRole::Runner)?;
    let dind_memory = memory(plan, budget, WorkerRole::Dind)?;
    let shared_memory = shared_memory(plan)?;
    let shared = cgroup_node(
        "/docker",
        true,
        runner_memory
            .checked_add(dind_memory)
            .and_then(|value| value.checked_sub(shared_memory))
            .ok_or(HostError::Journal)?,
        quota(budget.runner().nano_cpus)?
            .checked_add(quota(budget.dind().nano_cpus)?)
            .ok_or(HostError::Journal)?,
        1_024,
    );
    let runner_leaf = cgroup_node(
        "/docker/runner",
        false,
        runner_memory,
        quota(budget.runner().nano_cpus)?,
        512,
    );
    let dind_leaf = cgroup_node(
        "/docker/dind",
        false,
        dind_memory,
        quota(budget.dind().nano_cpus)?,
        512,
    );
    Ok([shared, runner_leaf, dind_leaf])
}

fn attachment(
    planned: &StorageProvisioningRole,
    contract: &StorageAttachmentContract,
    index: usize,
) -> Result<StorageAttachmentObservation, HostError> {
    let disk = planned.medium() == StorageMedium::Disk;
    let role = contract.role;
    let (magic, name) = if disk {
        (61_267, "ext4")
    } else {
        (0x0102_1994, "tmpfs")
    };
    let total = if disk {
        planned
            .charge_bytes()
            .checked_mul(2)
            .ok_or(HostError::Journal)?
    } else {
        planned.charge_bytes()
    };
    Ok(StorageAttachmentObservation {
        role: attachment_role(role, contract),
        target: contract.target.to_owned(),
        read_only: contract.read_only,
        executable_mount: true,
        mount_id: mount_id(contract, index),
        statx_mount_id: mount_id(contract, index),
        statx_inode: inode(contract),
        mount_root: mount_root(contract),
        mount_source: if disk { "/dev/vda1" } else { "tmpfs" }.to_owned(),
        mount_device_major: if disk { 254 } else { 0 },
        mount_device_minor: if disk { 1 } else { role as u32 + 1 },
        statx_device_major: if disk { 254 } else { 0 },
        statx_device_minor: if disk { 1 } else { role as u32 + 1 },
        filesystem_type_magic: magic,
        filesystem_type_name: name.to_owned(),
        filesystem_id: if disk { 9_001 } else { 100 + role as u64 },
        block_size: 4_096,
        total_bytes: total,
        free_bytes: planned.charge_bytes(),
        available_bytes: planned.charge_bytes(),
        inode_total: planned.charge_inodes(),
        inode_free: planned.charge_inodes(),
        inode_available: planned.charge_inodes(),
        inode_policy: match planned.inode_policy() {
            StorageInodePolicy::Finite => InodePolicy::Finite,
            StorageInodePolicy::DynamicBtrfs => InodePolicy::DynamicBtrfs,
            StorageInodePolicy::Unknown => InodePolicy::Unknown,
        },
    })
}

fn attachment_role(role: StorageRole, contract: &StorageAttachmentContract) -> AttachmentRole {
    match contract.volume_subpath {
        Some("runtime-identity") => AttachmentRole::RuntimeIdentity,
        Some("job-facts") => AttachmentRole::JobFacts,
        Some("source-proof/control") => AttachmentRole::SourceProofControl,
        Some("source-proof/inbox") => AttachmentRole::SourceProofInbox,
        _ => match role {
            StorageRole::RunnerRoot => AttachmentRole::RunnerRoot,
            StorageRole::RunnerHome => AttachmentRole::RunnerHome,
            StorageRole::RunnerTmp => AttachmentRole::RunnerTmp,
            StorageRole::RunnerShm => AttachmentRole::RunnerShm,
            StorageRole::SharedRun => AttachmentRole::SharedRun,
            StorageRole::DindRoot => AttachmentRole::DindRoot,
            StorageRole::DindData => AttachmentRole::DindData,
            StorageRole::DindTmp => AttachmentRole::DindTmp,
            StorageRole::DindShm => AttachmentRole::DindShm,
            StorageRole::EngineMetadata => AttachmentRole::EngineMetadata,
            StorageRole::RunnerWork | StorageRole::CacheLive | StorageRole::CacheStage => {
                AttachmentRole::RunnerWork
            }
        },
    }
}

fn mount_root(contract: &StorageAttachmentContract) -> String {
    match contract.volume_subpath {
        Some(subpath) => format!(
            "/var/lib/docker/volumes/{}/_data/{subpath}",
            contract.role.as_str()
        ),
        None if matches!(
            contract.role,
            StorageRole::RunnerRoot | StorageRole::DindRoot
        ) =>
        {
            "/".to_owned()
        }
        None if contract.role == StorageRole::EngineMetadata => "/var/lib/docker".to_owned(),
        None => format!("/var/lib/docker/volumes/{}/_data", contract.role.as_str()),
    }
}

fn mount_id(contract: &StorageAttachmentContract, index: usize) -> u64 {
    if contract.role == StorageRole::EngineMetadata {
        30 + index as u64
    } else {
        index as u64 + 1
    }
}

fn inode(contract: &StorageAttachmentContract) -> u64 {
    match contract.volume_subpath {
        Some("runtime-identity") => 301,
        Some("job-facts") => 302,
        Some("source-proof/control") => 304,
        Some("source-proof/inbox") => 104,
        _ if contract.role == StorageRole::SharedRun => 205,
        _ if contract.role == StorageRole::EngineMetadata => 30,
        _ => 1_000 + contract.role as u64,
    }
}

fn memory(
    plan: &StorageProvisioningPlan,
    budget: ResourceBudget,
    role: WorkerRole,
) -> Result<u64, HostError> {
    let retained = plan.roles().iter().try_fold(0_u64, |sum, role| {
        sum.checked_add(role.retained_memory_bytes())
            .ok_or(HostError::Journal)
    })?;
    let shared = shared_memory(plan)?;
    let base = match role {
        WorkerRole::Runner => u64::try_from(budget.runner().memory_bytes)
            .map_err(|_| HostError::Journal)?
            .checked_add(retained)
            .and_then(|value| value.checked_add(shared)),
        WorkerRole::Dind => u64::try_from(budget.dind().memory_bytes).ok(),
    };
    base.ok_or(HostError::Journal)
}

fn shared_memory(plan: &StorageProvisioningPlan) -> Result<u64, HostError> {
    plan.roles()
        .iter()
        .filter(|role| {
            matches!(
                role.role(),
                StorageRole::RunnerHome | StorageRole::RunnerWork | StorageRole::SharedRun
            )
        })
        .try_fold(0_u64, |sum, role| {
            sum.checked_add(role.retained_memory_bytes())
                .ok_or(HostError::Journal)
        })
}

fn quota(nano_cpus: i64) -> Result<u64, HostError> {
    u64::try_from(nano_cpus / 10_000).map_err(|_| HostError::Journal)
}

fn cgroup_node(
    path: &str,
    root: bool,
    memory_max_bytes: u64,
    cpu_quota_micros: u64,
    pids_max: u64,
) -> CgroupNodeObservation {
    CgroupNodeObservation {
        path: path.to_owned(),
        root,
        memory_max_bytes: Some(memory_max_bytes),
        memory_current_bytes: Some(1_048_576),
        swap_max_bytes: Some(memory_max_bytes),
        swap_current_bytes: Some(0),
        cpu_quota_micros: Some(cpu_quota_micros),
        cpu_period_micros: Some(100_000),
        cpuset_cpus: Some(vec![0, 1]),
        pids_max: Some(pids_max),
        pids_current: Some(8),
    }
}

fn process(host_pid: u32, start_ticks: u64, cgroup_path: &str) -> ProcessWitness {
    ProcessWitness {
        host_pid,
        start_ticks,
        mount_namespace_id: 4_000 + u64::from(host_pid),
        mount_namespace_device_major: 0,
        mount_namespace_device_minor: 4,
        namespace_pids: vec![1],
        cgroup_path: cgroup_path.to_owned(),
    }
}

fn role_name(role: WorkerRole) -> &'static str {
    match role {
        WorkerRole::Runner => "runner",
        WorkerRole::Dind => "dind",
    }
}
