// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::{RunnerReference, SourceMetadata};

use crate::journal::{AssignmentIdentity, StorageRole, VerifiedMetadataInitializationHandoff};
use crate::launch::bootstrap::{
    BootstrapStartReceipt, StorageObservationFixture, VerifiedCreatedStorageObject,
    VerifiedStorageResourceBinding,
};
use crate::worker::execution_authorization::{ChannelIdentity, VerifiedProofChannelBinding};
use crate::worker::storage_initialization::{
    ObservedStorageInitialization, VerifiedStorageInitializationReady,
};

use super::super::{TestResult, channel};
use super::{Fixture, SCALE_SET_ID};

pub(super) struct InitializationRecord {
    pub(super) claim: crate::journal::StorageInitializationClaim,
    pub(super) observed: ObservedStorageInitialization,
    pub(super) held: VerifiedMetadataInitializationHandoff,
    pub(super) objects: Vec<VerifiedCreatedStorageObject>,
}

pub(super) struct ReservedExecution {
    pub(super) request: AssignmentIdentity,
    pub(super) request_id: i64,
    pub(super) reservation_id: i64,
    pub(super) intent_id: i64,
    pub(super) runner: RunnerReference,
    pub(super) runner_container_id: String,
    pub(super) dind_container_id: String,
    pub(super) source_metadata: SourceMetadata,
    pub(super) observation: StorageObservationFixture,
}

pub(super) struct ChannelProofs<'a> {
    pub(super) initialization: &'a InitializationRecord,
    pub(super) started: &'a BootstrapStartReceipt,
    pub(super) storage: &'a VerifiedStorageInitializationReady,
}

impl Fixture {
    pub(super) fn build_channel(
        &self,
        reserved: &ReservedExecution,
        binding: &VerifiedStorageResourceBinding,
        proofs: &ChannelProofs<'_>,
    ) -> TestResult<VerifiedProofChannelBinding> {
        let metadata = proofs
            .initialization
            .objects
            .iter()
            .find(|object| object.role() == StorageRole::EngineMetadata)
            .ok_or("metadata object")?;
        let identity = ChannelIdentity {
            reservation_id: reserved.reservation_id,
            operation_id: reserved.intent_id,
            connection_id: self.scope.connection_id().as_str(),
            scale_set_id: SCALE_SET_ID,
            request_id: reserved.request_id,
            runner_name: &reserved.runner.name,
        };
        channel::build(&channel::ChannelFixture {
            observation: &reserved.observation,
            binding,
            initialization: proofs.storage,
            started: proofs.started,
            metadata,
            identity: &identity,
            runner: &reserved.runner,
        })
    }
}
