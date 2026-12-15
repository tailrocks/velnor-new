// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_resource_probe::execution_channel_wire::{
    ExecutionChannelDirectory, ExecutionChannelObservation,
};
use velnor_runner_github::RunnerReference;

use crate::launch::bootstrap::{
    BootstrapStartReceipt, StorageObservationFixture, VerifiedCreatedStorageObject,
    VerifiedStorageResourceBinding,
};
use crate::worker::execution_authorization::{
    ChannelIdentity, MeasuredChannel, VerifiedProofChannelBinding, verify_measured_channel,
};
use crate::worker::storage_initialization::VerifiedStorageInitializationReady;

use super::TestResult;

pub(super) const GUEST_BOOT_ID: &str = "01234567-89ab-cdef-0123-456789abcdef";

const CONTROL_TARGET: &str = "/opt/velnor/source-proof/control";
const INBOX_TARGET: &str = "/opt/velnor/source-proof/inbox";
const JOB_FACTS_TARGET: &str = "/opt/velnor/job-facts";

pub(super) struct ChannelFixture<'a> {
    pub(super) observation: &'a StorageObservationFixture,
    pub(super) binding: &'a VerifiedStorageResourceBinding,
    pub(super) initialization: &'a VerifiedStorageInitializationReady,
    pub(super) started: &'a BootstrapStartReceipt,
    pub(super) metadata: &'a VerifiedCreatedStorageObject,
    pub(super) identity: &'a ChannelIdentity<'a>,
    pub(super) runner: &'a RunnerReference,
}

pub(super) fn build(fixture: &ChannelFixture<'_>) -> TestResult<VerifiedProofChannelBinding> {
    let binding = fixture.binding;
    let facts = fixture.initialization.job_facts();
    let observation = ExecutionChannelObservation {
        schema_version: 3,
        operation_id: format!("{:032x}", binding.reservation_id()),
        guest_boot_id: binding.guest_boot_id().to_owned(),
        mount_namespace_id: 4_026_531_840,
        control: observed_directory(
            binding,
            &Observed {
                target: CONTROL_TARGET,
                inode: None,
                owner: (0, 0, 0o555),
            },
        )?,
        inbox: observed_directory(
            binding,
            &Observed {
                target: INBOX_TARGET,
                inode: None,
                owner: (1_000, 1_000, 0o700),
            },
        )?,
        job_facts: observed_directory(
            binding,
            &Observed {
                target: JOB_FACTS_TARGET,
                inode: Some(facts.inode()),
                owner: (facts.owner().0, facts.owner().1, facts.mode()),
            },
        )?,
    };
    Ok(verify_measured_channel(&MeasuredChannel {
        engine: fixture.observation.engine(),
        identity: fixture.identity,
        started: fixture.started,
        storage: binding,
        metadata: fixture.metadata,
        runner: fixture.runner,
        observation: &observation,
    })?)
}

struct Observed {
    target: &'static str,
    inode: Option<u64>,
    owner: (u32, u32, u32),
}

fn observed_directory(
    binding: &VerifiedStorageResourceBinding,
    observed: &Observed,
) -> TestResult<ExecutionChannelDirectory> {
    let attachment = binding
        .attachments()
        .iter()
        .find(|attachment| {
            attachment.observer() == crate::journal::StorageObserver::Runner
                && attachment.container_id() == Some(binding.runner_container_id())
                && attachment.target() == observed.target
        })
        .ok_or("channel attachment")?;
    let read_only = attachment.read_only();
    Ok(ExecutionChannelDirectory {
        target: observed.target.to_owned(),
        inode: observed.inode.unwrap_or_else(|| attachment.statx_inode()),
        owner_uid: observed.owner.0,
        owner_gid: observed.owner.1,
        mode: observed.owner.2,
        mount_id: attachment.mount_id(),
        statx_mount_id: attachment.mount_id(),
        mount_root: attachment.mount_root().to_owned(),
        mount_source: if read_only { "/dev/vda1" } else { "tmpfs" }.to_owned(),
        mount_device_major: attachment.device().0,
        mount_device_minor: attachment.device().1,
        statx_device_major: attachment.statx_device().0,
        statx_device_minor: attachment.statx_device().1,
        filesystem_type_magic: attachment.fs_type_magic(),
        filesystem_type_name: if read_only { "ext4" } else { "tmpfs" }.to_owned(),
        filesystem_id: attachment.filesystem_id(),
        read_only,
        executable_mount: true,
    })
}
