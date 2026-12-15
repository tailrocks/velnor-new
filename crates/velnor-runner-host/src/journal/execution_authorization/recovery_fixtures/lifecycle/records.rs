// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::{RunnerReference, SourceMetadata};

use crate::journal::{AssignmentIdentity, VerifiedMetadataInitializationHandoff};
use crate::launch::bootstrap::{StorageObservationFixture, VerifiedCreatedStorageObject};
use crate::worker::storage_initialization::ObservedStorageInitialization;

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
