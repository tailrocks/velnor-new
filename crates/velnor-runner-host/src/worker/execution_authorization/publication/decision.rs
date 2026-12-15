// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::ExecutionDecisionDeliveryReceipt;

#[cfg(test)]
use super::super::VerifiedProofChannelBinding;
#[cfg(test)]
use super::{DECISION_PATH, control_file_for_test};

impl ExecutionDecisionDeliveryReceipt {
    pub(crate) const fn reservation_id(&self) -> i64 {
        self.reservation_id
    }

    pub(crate) const fn operation_id(&self) -> i64 {
        self.operation_id
    }

    pub(crate) fn connection_id(&self) -> &str {
        &self.connection_id
    }

    pub(crate) const fn scale_set_id(&self) -> i64 {
        self.scale_set_id
    }

    pub(crate) const fn witness_request_id(&self) -> i64 {
        self.witness_request_id
    }

    pub(crate) const fn actual_request_id(&self) -> i64 {
        self.actual_request_id
    }

    pub(crate) fn engine_id(&self) -> &str {
        &self.engine_id
    }

    pub(crate) fn docker_root_digest(&self) -> &str {
        &self.docker_root_digest
    }

    pub(crate) const fn runner_id(&self) -> i64 {
        self.runner_id
    }

    pub(crate) fn runner_name(&self) -> &str {
        &self.runner_name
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

    pub(crate) fn challenge(&self) -> &str {
        &self.challenge
    }

    pub(crate) const fn policy_generation(&self) -> u64 {
        self.policy_generation
    }

    pub(crate) fn policy_digest(&self) -> &str {
        &self.policy_digest
    }

    pub(crate) fn request_digest(&self) -> &str {
        &self.request_digest
    }

    pub(crate) fn decision_digest(&self) -> &str {
        &self.decision_digest
    }

    pub(crate) fn channel_digest(&self) -> &str {
        &self.channel_digest
    }

    pub(crate) fn metadata_volume_name(&self) -> &str {
        &self.metadata_volume_name
    }

    pub(crate) fn metadata_volume_id(&self) -> &str {
        &self.metadata_volume_id
    }

    pub(crate) const fn control_directory_inode(&self) -> u64 {
        self.file.control_directory_inode
    }

    pub(crate) fn path(&self) -> &str {
        &self.file.path
    }

    pub(crate) const fn file_identity(&self) -> (u64, u64) {
        (self.file.inode, self.file.bytes)
    }

    pub(crate) const fn file_owner(&self) -> (u32, u32) {
        (self.file.uid, self.file.gid)
    }

    pub(crate) const fn file_mode(&self) -> u32 {
        self.file.mode
    }

    pub(crate) const fn mount_id(&self) -> u64 {
        self.file.mount_id
    }

    pub(crate) const fn device(&self) -> (u32, u32) {
        (self.file.device_major, self.file.device_minor)
    }

    pub(crate) const fn statx_device(&self) -> (u32, u32) {
        (self.file.statx_device_major, self.file.statx_device_minor)
    }

    pub(crate) const fn fs_type_magic(&self) -> u64 {
        self.file.fs_type_magic
    }

    pub(crate) const fn filesystem_id(&self) -> u64 {
        self.file.filesystem_id
    }

    pub(crate) fn filesystem_instance_digest(&self) -> &str {
        &self.file.filesystem_instance_digest
    }

    pub(crate) const fn read_only(&self) -> bool {
        self.file.read_only
    }

    pub(crate) const fn no_copy(&self) -> bool {
        self.file.no_copy
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        claim: &crate::journal::execution_authorization::ExecutionDecisionDeliveryClaim,
        channel: &VerifiedProofChannelBinding,
        metadata: &crate::journal::VerifiedMetadataInitialization,
        inode: u64,
    ) -> Result<Self, crate::error::HostError> {
        Ok(Self {
            reservation_id: claim.reservation_id(),
            operation_id: claim.operation_id(),
            connection_id: claim.connection_id().to_owned(),
            scale_set_id: claim.scale_set_id(),
            witness_request_id: claim.witness_request_id(),
            actual_request_id: claim.actual_request_id(),
            engine_id: claim.engine_id().to_owned(),
            docker_root_digest: claim.docker_root_digest().to_owned(),
            runner_id: claim.runner_id(),
            runner_name: claim.runner_name().to_owned(),
            runner_container_id: claim.runner_container_id().to_owned(),
            dind_container_id: claim.dind_container_id().to_owned(),
            instance_binding_digest: claim.instance_binding_digest().to_owned(),
            challenge: claim.challenge().to_owned(),
            policy_generation: u64::try_from(claim.generation())
                .map_err(|_| crate::error::HostError::Identity)?,
            policy_digest: claim.policy_digest().to_owned(),
            request_digest: claim.request_digest().to_owned(),
            decision_digest: claim.decision_digest().to_owned(),
            channel_digest: claim.channel_digest().to_owned(),
            metadata_volume_name: metadata.metadata_volume_name().to_owned(),
            metadata_volume_id: metadata.metadata_volume_id().to_owned(),
            file: control_file_for_test(
                DECISION_PATH,
                inode,
                claim.canonical_bytes().len(),
                channel,
            )?,
        })
    }
}
