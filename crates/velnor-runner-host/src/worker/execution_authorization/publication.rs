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
fn control_file_for_test(
    path: &str,
    inode: u64,
    bytes: usize,
    channel: &VerifiedProofChannelBinding,
) -> Result<ControlFileReceipt, crate::error::HostError> {
    let mount = channel.control();
    Ok(ControlFileReceipt {
        path: path.to_owned(),
        inode,
        bytes: u64::try_from(bytes).map_err(|_| crate::error::HostError::Identity)?,
        control_directory_inode: mount.directory_inode,
        uid: ROOT_UID,
        gid: ROOT_UID,
        mode: CONTROL_FILE_MODE,
        mount_id: mount.mount_id,
        device_major: mount.device_major,
        device_minor: mount.device_minor,
        statx_device_major: mount.statx_device_major,
        statx_device_minor: mount.statx_device_minor,
        fs_type_magic: mount.fs_type_magic,
        filesystem_id: mount.filesystem_id,
        filesystem_instance_digest: mount.filesystem_instance_digest.clone(),
        read_only: mount.read_only,
        no_copy: mount.no_copy,
    })
}

mod production;
pub(crate) use production::{
    VerifiedMetadataVolume, challenge_publication_receipt, decision_delivery_receipt,
    inspect_metadata_volume,
};
