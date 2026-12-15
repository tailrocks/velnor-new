// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod adapter;
mod pending;
mod process;
mod proof;
mod ready;
pub(crate) mod request_result;
pub(crate) mod specification;
mod verification;

#[cfg(test)]
pub(crate) use adapter::{
    InitializerFixture, create_response_evidence, created_for_test as initializer_created_for_test,
    removed_for_test as initializer_removed_for_test,
    started_for_test as initializer_started_for_test,
};
pub(crate) use adapter::{finish_after_pair_mounts, initialize, recover_absent};
pub(crate) use pending::PendingStorageInitialization;
pub(crate) use proof::{
    StorageInitializerCreateResponse, VerifiedStorageInitializerAbortRemoval,
    VerifiedStorageInitializerAbsent, VerifiedStorageInitializerAwaitingHandoff,
    VerifiedStorageInitializerCreated, VerifiedStorageInitializerRemoved,
    VerifiedStorageInitializerResult, VerifiedStorageInitializerStarted,
};
pub(crate) use ready::VerifiedStorageInitializationReady;
pub(crate) use request_result::ObservedStorageInitialization;
pub(crate) use specification::{StorageInitializationImage, StorageInitializationLimits};
pub(crate) use verification::pre_jit_container_matches;
