// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[cfg(test)]
use super::VerifiedProofChannelBinding;

const CHALLENGE_PATH: &str = "/opt/velnor/source-proof/control/challenge.json";
const DECISION_PATH: &str = "/opt/velnor/source-proof/control/decision.json";
const CONTROL_FILE_MODE: u32 = 0o444;
const ROOT_UID: u32 = 0;

const MAX_CONTROL_FILE_BYTES: u64 = 8 * 1024;

struct ControlFileReceipt {
    path: String,
    inode: u64,
    bytes: u64,
    control_directory_inode: u64,
    uid: u32,
    gid: u32,
    mode: u32,
    mount_id: u64,
    device_major: u32,
    device_minor: u32,
    statx_device_major: u32,
    statx_device_minor: u32,
    fs_type_magic: u64,
    filesystem_id: u64,
    filesystem_instance_digest: String,

    read_only: bool,
    no_copy: bool,
}

pub(crate) struct ExecutionChallengePublicationReceipt {
    reservation_id: i64,
    operation_id: i64,
    connection_id: String,
    scale_set_id: i64,
    witness_request_id: i64,
    engine_id: String,
    docker_root_digest: String,
    runner_id: i64,
    runner_name: String,
    runner_container_id: String,
    dind_container_id: String,
    instance_binding_digest: String,
    challenge: String,
    policy_generation: u64,
    policy_digest: String,
    channel_digest: String,
    metadata_volume_name: String,
    metadata_volume_id: String,
    challenge_digest: String,
    file: ControlFileReceipt,
}

pub(crate) struct ExecutionDecisionDeliveryReceipt {
    reservation_id: i64,
    operation_id: i64,
    connection_id: String,
    scale_set_id: i64,
    witness_request_id: i64,
    actual_request_id: i64,
    engine_id: String,
    docker_root_digest: String,
    runner_id: i64,
    runner_name: String,
    runner_container_id: String,
    dind_container_id: String,
    instance_binding_digest: String,
    challenge: String,
    policy_generation: u64,
    policy_digest: String,
    request_digest: String,
    decision_digest: String,
    channel_digest: String,
    metadata_volume_name: String,
    metadata_volume_id: String,
    file: ControlFileReceipt,
}

mod challenge;
mod decision;

#[cfg(test)]
fn publication_record_for_test(
    path: &str,
    inode: u64,
    bytes: usize,
    kind: velnor_resource_probe::execution_publication::ExecutionPublicationKind,
    digest: &str,
    channel: &VerifiedProofChannelBinding,
) -> Result<
    velnor_resource_probe::execution_publication::ExecutionPublicationRecord,
    crate::error::HostError,
> {
    let directory = channel.control_directory();
    let observation = channel.observation();
    Ok(
        velnor_resource_probe::execution_publication::ExecutionPublicationRecord {
            schema_version: 1,
            operation_id: observation.operation_id.clone(),
            guest_boot_id: observation.guest_boot_id.clone(),
            mount_namespace_id: observation.mount_namespace_id,
            kind,
            payload_sha256: digest.to_owned(),
            file: velnor_resource_probe::execution_publication::ExecutionPublicationFile {
                path: path.to_owned(),
                control_directory_inode: directory.inode,
                inode,
                bytes: u64::try_from(bytes).map_err(|_| crate::error::HostError::Identity)?,
                owner_uid: ROOT_UID,
                owner_gid: ROOT_UID,
                mode: CONTROL_FILE_MODE,
                mount_id: directory.mount_id,
                statx_mount_id: directory.statx_mount_id,
                mount_device_major: directory.mount_device_major,
                mount_device_minor: directory.mount_device_minor,
                statx_device_major: directory.statx_device_major,
                statx_device_minor: directory.statx_device_minor,
                filesystem_type_magic: directory.filesystem_type_magic,
                filesystem_id: directory.filesystem_id,
                mount_root: directory
                    .mount_root
                    .strip_suffix("/source-proof/control")
                    .filter(|root| !root.is_empty())
                    .unwrap_or("/")
                    .to_owned(),
                mount_source: directory.mount_source.clone(),
                readback_sha256: digest.to_owned(),
            },
        },
    )
}

mod production;
pub(crate) use production::{
    VerifiedMetadataVolume, challenge_publication_receipt, decision_delivery_receipt,
    inspect_metadata_volume,
};
