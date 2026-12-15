// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_resource_probe::{
    execution_channel_wire::ExecutionChannelDirectory,
    job_facts_wire::{
        JobFactsPublicationContext, JobFactsPublicationFile, JobFactsPublicationRecord,
        JobFactsRuntimeIdentityDirectory,
    },
};

use crate::{
    config::RepositoryConnection,
    error::HostError,
    journal::{ConnectionJournal, JobFactsPublicationClaim},
    worker::{
        execution_authorization::VerifiedProofChannelBinding,
        storage_initialization::VerifiedStorageInitializationReady,
    },
};

pub(crate) async fn job_facts_publication_for_test(
    journal: &ConnectionJournal,
    claim: &JobFactsPublicationClaim,
    ready: &VerifiedStorageInitializationReady,
    channel: &VerifiedProofChannelBinding,
    connection: &RepositoryConnection,
    guest_image: &[u8],
) -> Result<crate::launch::bootstrap::JobFactsPublication, HostError> {
    let guest_image_sha256 = super::sha256_hex(guest_image);
    let snapshot = journal
        .job_facts_snapshot(claim, ready, channel, &guest_image_sha256)
        .await?;
    if snapshot.physical_binding_digest() != claim.instance_binding_digest()
        || channel.instance_binding_digest() != claim.instance_binding_digest()
    {
        return Err(HostError::Identity);
    }
    let runtime = ready.runtime_identity();
    let runtime_identity = JobFactsRuntimeIdentityDirectory {
        device_major: runtime.device().0,
        device_minor: runtime.device().1,
        inode: runtime.inode(),
        owner_uid: runtime.owner().0,
        owner_gid: runtime.owner().1,
        mode: runtime.mode(),
    };
    let binding = super::job_facts_publication_binding(claim, ready, connection, guest_image)?;
    let request = super::request::job_facts_request(
        "0123456789abcdef0123456789abcdef",
        &channel.observation().guest_boot_id,
        snapshot.bytes(),
        channel.job_facts_directory(),
        guest_image,
        runtime_identity,
        &binding,
    )?;
    let record = external_record(&request, channel, ready, guest_image);
    crate::launch::bootstrap::job_facts_publication(
        claim, &snapshot, ready, channel, &request, &record,
    )
}

fn external_record(
    request: &JobFactsPublicationContext,
    channel: &VerifiedProofChannelBinding,
    ready: &VerifiedStorageInitializationReady,
    guest_image: &[u8],
) -> JobFactsPublicationRecord {
    let mut directory = channel.job_facts_directory().clone();
    directory.mount_root = "/".to_owned();
    directory.read_only = false;
    let runtime = ready.runtime_identity();
    let runtime_identity_directory = ExecutionChannelDirectory {
        target: "/opt/velnor/runtime-identity".to_owned(),
        inode: runtime.inode(),
        owner_uid: runtime.owner().0,
        owner_gid: runtime.owner().1,
        mode: runtime.mode(),
        statx_device_major: runtime.device().0,
        statx_device_minor: runtime.device().1,
        ..directory.clone()
    };
    JobFactsPublicationRecord {
        schema_version: 2,
        operation_id: request.operation_id.clone(),
        guest_boot_id: request.expected_guest_boot_id.clone(),
        mount_namespace_id: channel.observation().mount_namespace_id,
        payload_sha256: request.payload_sha256.clone(),
        guest_image_sha256: request.guest_image_sha256.clone(),
        publication_binding_sha256: request.publication_binding_sha256.clone(),
        directory,
        runtime_identity_directory,
        file: JobFactsPublicationFile {
            path: "/opt/velnor/job-facts/storage-cache-admission.json".to_owned(),
            inode: 1,
            bytes: request.payload_hex.len() as u64 / 2,
            owner_uid: 0,
            owner_gid: 0,
            mode: 0o444,
            readback_sha256: request.job_facts_sha256.clone(),
        },
        guest_image_file: JobFactsPublicationFile {
            path: "/opt/velnor/runtime-identity/guest-image.json".to_owned(),
            inode: 2,
            bytes: guest_image.len() as u64,
            owner_uid: 0,
            owner_gid: 0,
            mode: 0o444,
            readback_sha256: request.guest_image_sha256.clone(),
        },
    }
}
