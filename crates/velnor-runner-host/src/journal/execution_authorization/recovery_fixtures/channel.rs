// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_resource_probe::execution_channel_wire::{
    ExecutionChannelDirectory, ExecutionChannelObservation,
};
use velnor_runner_github::RunnerReference;

use crate::journal::VerifiedMetadataInitialization;
use crate::launch::bootstrap::VerifiedStorageResourceBinding;
use crate::worker::execution_authorization::{
    ProofChannelBindingInput, ProofChannelMount, VerifiedProofChannelBinding,
};
use crate::worker::storage_initialization::ObservedStorageInitialization;

use super::TestResult;

pub(super) const GUEST_BOOT_ID: &str = "01234567-89ab-cdef-0123-456789abcdef";

pub(super) fn build(
    binding: &VerifiedStorageResourceBinding,
    metadata: &VerifiedMetadataInitialization,
    initialization: &ObservedStorageInitialization,
    connection_id: &str,
    scale_set_id: i64,
    request_id: i64,
    runner: &RunnerReference,
) -> TestResult<VerifiedProofChannelBinding> {
    let (control, mut control_mount) = directory(&DirectorySpec {
        target: "/opt/velnor/source-proof/control",
        subpath: "source-proof/control",
        inode: 101,
        mount_id: 11,
        owner: (0, 0, 0o555),
        read_only: true,
        device: (254, 1),
        filesystem: (0xef53, "ext4"),
        filesystem_id: 77,
    });
    let (inbox, mut inbox_mount) = directory(&DirectorySpec {
        target: "/opt/velnor/source-proof/inbox",
        subpath: "source-proof/inbox",
        inode: 202,
        mount_id: 22,
        owner: (1_000, 1_000, 0o700),
        read_only: false,
        device: (0, 1),
        filesystem: (0x0102_1994, "tmpfs"),
        filesystem_id: 78,
    });
    let facts = initialization.job_facts();
    let (job_facts, mut job_facts_mount) = directory(&DirectorySpec {
        target: "/opt/velnor/job-facts",
        subpath: "job-facts",
        inode: facts.inode(),
        mount_id: facts.mount_id() + 30,
        owner: (facts.owner().0, facts.owner().1, facts.mode()),
        read_only: true,
        device: facts.device(),
        filesystem: (0xef53, "ext4"),
        filesystem_id: 77,
    });
    measure_mounts(
        binding,
        [
            (&control, &mut control_mount),
            (&inbox, &mut inbox_mount),
            (&job_facts, &mut job_facts_mount),
        ],
    );
    let observation = ExecutionChannelObservation {
        schema_version: 3,
        operation_id: format!("{:032x}", binding.reservation_id()),
        guest_boot_id: GUEST_BOOT_ID.to_owned(),
        mount_namespace_id: 4_026_531_840,
        control,
        inbox,
        job_facts,
    };
    Ok(VerifiedProofChannelBinding::from_measured(
        ProofChannelBindingInput {
            reservation_id: binding.reservation_id(),
            operation_id: binding.operation_id(),
            connection_id: connection_id.to_owned(),
            scale_set_id,
            witness_request_id: request_id,
            engine_id: binding.engine_id().to_owned(),
            docker_root_digest: binding.docker_root_digest().to_owned(),
            runner_id: runner.id,
            runner_name: runner.name.clone(),
            runner_container_id: binding.runner_container_id().to_owned(),
            dind_container_id: binding.dind_container_id().to_owned(),
            instance_binding_digest: binding.instance_binding_digest().to_owned(),
            metadata_volume_name: metadata.metadata_volume_name().to_owned(),
            metadata_volume_id: metadata.metadata_volume_id().to_owned(),
            control: control_mount,
            inbox: inbox_mount,
            job_facts: job_facts_mount,
            observation,
            dind_attachment_absent: true,
        },
    )?)
}

fn measure_mounts(
    binding: &VerifiedStorageResourceBinding,
    mounts: [(&ExecutionChannelDirectory, &mut ProofChannelMount); 3],
) {
    for (observed, mount) in mounts {
        mount.filesystem_instance_digest = crate::launch::filesystem_instance_digest(
            &crate::launch::FilesystemInstanceDigestInput {
                engine_id: binding.engine_id(),
                docker_root_digest: binding.docker_root_digest(),
                guest_boot_id: GUEST_BOOT_ID.as_bytes(),
                mount_source: observed.mount_source.as_bytes(),
                filesystem_type_name: observed.filesystem_type_name.as_bytes(),
                filesystem_type_magic: observed.filesystem_type_magic,
                mount_device_major: observed.mount_device_major,
                mount_device_minor: observed.mount_device_minor,
                statx_device_major: observed.statx_device_major,
                statx_device_minor: observed.statx_device_minor,
                filesystem_id: observed.filesystem_id,
            },
        );
    }
}

struct DirectorySpec {
    target: &'static str,
    subpath: &'static str,
    inode: u64,
    mount_id: u64,
    owner: (u32, u32, u32),
    read_only: bool,
    device: (u32, u32),
    filesystem: (u64, &'static str),
    filesystem_id: u64,
}

fn directory(spec: &DirectorySpec) -> (ExecutionChannelDirectory, ProofChannelMount) {
    let directory = ExecutionChannelDirectory {
        target: spec.target.to_owned(),
        inode: spec.inode,
        owner_uid: spec.owner.0,
        owner_gid: spec.owner.1,
        mode: spec.owner.2,
        mount_id: spec.mount_id,
        statx_mount_id: spec.mount_id,
        mount_root: format!("/{}", spec.subpath),
        mount_source: if spec.read_only {
            "/dev/vda1".to_owned()
        } else {
            "tmpfs".to_owned()
        },
        mount_device_major: spec.device.0,
        mount_device_minor: spec.device.1,
        statx_device_major: spec.device.0,
        statx_device_minor: spec.device.1,
        filesystem_type_magic: spec.filesystem.0,
        filesystem_type_name: spec.filesystem.1.to_owned(),
        filesystem_id: spec.filesystem_id,
        read_only: spec.read_only,
        executable_mount: true,
    };
    let mount = ProofChannelMount {
        target: spec.target.to_owned(),
        subpath: spec.subpath.to_owned(),
        mount_id: spec.mount_id,
        device_major: spec.device.0,
        device_minor: spec.device.1,
        statx_device_major: spec.device.0,
        statx_device_minor: spec.device.1,
        fs_type_magic: spec.filesystem.0,
        filesystem_id: spec.filesystem_id,
        filesystem_instance_digest: String::new(),
        directory_inode: spec.inode,
        owner_uid: spec.owner.0,
        owner_gid: spec.owner.1,
        mode: spec.owner.2,
        read_only: spec.read_only,
        no_copy: true,
    };
    (directory, mount)
}
