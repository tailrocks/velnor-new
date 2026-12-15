// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod network;
#[cfg(test)]
pub(crate) use network::remove_unbound_v48_for_test;
pub(crate) mod pair;
pub(crate) mod storage_object;

pub(crate) use network::{
    remove_owned_network, remove_owned_network_for_jit_conflict,
    remove_owned_network_for_retirement, remove_owned_network_for_unbound_retirement,
};

pub(in crate::launch::bootstrap) use network::validate_pre_jit_network;
pub(crate) use network::{
    VerifiedStorageNetworkCreated, VerifiedStorageNetworkRemoved, create_owned_network,
};
pub use pair::runner_pair_environment;
pub(crate) use pair::{
    BootstrapPairInput, PendingBootstrapPair, StartedBootstrapPair, start_bootstrap_pair,
};
pub(crate) use pair::{PairCreate, verify_pre_jit_created};
pub(in crate::launch::bootstrap) use pair::{PairSpecContext, create_spec, create_spec_sha256};
pub(in crate::launch::bootstrap) use storage_object::verify_pre_jit_volume;
pub(crate) use storage_object::{create_metadata_storage_object, create_storage_object};

pub(crate) struct VerifiedBootstrapMountHandoff {
    connection_id: String,
    reservation_id: i64,
    operation_id: i64,
    engine_id: String,
    docker_root_digest: String,
    metadata_volume_name: String,
    metadata_volume_id: String,
    layout_digest: String,
    runner_container_id: String,
    dind_container_id: String,
    mount_evidence_digest: String,
}

impl VerifiedBootstrapMountHandoff {
    pub(crate) fn connection_id(&self) -> &str {
        &self.connection_id
    }
    pub(crate) const fn reservation_id(&self) -> i64 {
        self.reservation_id
    }
    pub(crate) const fn operation_id(&self) -> i64 {
        self.operation_id
    }
    pub(crate) fn engine_id(&self) -> &str {
        &self.engine_id
    }
    pub(crate) fn docker_root_digest(&self) -> &str {
        &self.docker_root_digest
    }
    pub(crate) fn metadata_volume_name(&self) -> &str {
        &self.metadata_volume_name
    }
    pub(crate) fn metadata_volume_id(&self) -> &str {
        &self.metadata_volume_id
    }
    pub(crate) fn layout_digest(&self) -> &str {
        &self.layout_digest
    }
    pub(crate) fn runner_container_id(&self) -> &str {
        &self.runner_container_id
    }
    pub(crate) fn dind_container_id(&self) -> &str {
        &self.dind_container_id
    }
    pub(crate) fn mount_evidence_digest(&self) -> &str {
        &self.mount_evidence_digest
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        handoff: &crate::journal::VerifiedMetadataInitializationHandoff,
        claim: &crate::journal::BootstrapStartClaim,
    ) -> Self {
        Self {
            connection_id: handoff.connection_id().to_owned(),
            reservation_id: handoff.reservation_id(),
            operation_id: handoff.operation_id(),
            engine_id: handoff.engine_id().to_owned(),
            docker_root_digest: handoff.docker_root_digest().to_owned(),
            metadata_volume_name: handoff.metadata_volume_name().to_owned(),
            metadata_volume_id: handoff.metadata_volume_id().to_owned(),
            layout_digest: handoff.layout_digest().to_owned(),
            runner_container_id: claim.runner_container_id().to_owned(),
            dind_container_id: claim.dind_container_id().to_owned(),
            mount_evidence_digest: "e".repeat(64),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootstrapContainerRole {
    Runner,

    Dind,
}

pub(crate) struct VerifiedBootstrapContainerCreated {
    reservation_id: i64,
    operation_id: i64,
    engine_id: String,
    docker_root_digest: String,
    role: BootstrapContainerRole,
    container_name: String,
    container_id: String,
}

impl VerifiedBootstrapContainerCreated {
    pub(crate) const fn reservation_id(&self) -> i64 {
        self.reservation_id
    }

    pub(crate) const fn operation_id(&self) -> i64 {
        self.operation_id
    }

    pub(crate) fn engine_id(&self) -> &str {
        &self.engine_id
    }

    pub(crate) fn docker_root_digest(&self) -> &str {
        &self.docker_root_digest
    }

    pub(crate) const fn role(&self) -> BootstrapContainerRole {
        self.role
    }

    pub(crate) fn container_name(&self) -> &str {
        &self.container_name
    }

    pub(crate) fn container_id(&self) -> &str {
        &self.container_id
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        claim: &crate::journal::BootstrapContainerCreateClaim,
        container_id: &str,
    ) -> Self {
        Self {
            reservation_id: claim.reservation_id(),
            operation_id: claim.operation_id(),
            engine_id: claim.engine_id().to_owned(),
            docker_root_digest: claim.docker_root_digest().to_owned(),
            role: claim.role(),
            container_name: claim.container_name().to_owned(),
            container_id: container_id.to_owned(),
        }
    }
}

pub(crate) struct VerifiedCreatedStorageObject {
    reservation_id: i64,
    operation_id: i64,
    engine_id: String,
    docker_root_digest: String,
    role: crate::journal::StorageRole,
    docker_name: String,
    docker_id: String,
}

impl VerifiedCreatedStorageObject {
    pub(crate) const fn reservation_id(&self) -> i64 {
        self.reservation_id
    }

    pub(crate) const fn operation_id(&self) -> i64 {
        self.operation_id
    }

    pub(crate) fn engine_id(&self) -> &str {
        &self.engine_id
    }

    pub(crate) fn docker_root_digest(&self) -> &str {
        &self.docker_root_digest
    }

    pub(crate) const fn role(&self) -> crate::journal::StorageRole {
        self.role
    }

    pub(crate) fn docker_name(&self) -> &str {
        &self.docker_name
    }

    pub(crate) fn docker_id(&self) -> &str {
        &self.docker_id
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        reservation_id: i64,
        operation_id: i64,
        engine_id: &str,
        docker_root_digest: &str,
        role: crate::journal::StorageRole,
        docker_name: &str,
    ) -> Self {
        Self {
            reservation_id,
            operation_id,
            engine_id: engine_id.to_owned(),
            docker_root_digest: docker_root_digest.to_owned(),
            role,
            docker_name: docker_name.to_owned(),
            docker_id: docker_name.to_owned(),
        }
    }
}

pub(crate) struct BootstrapStartReceipt {
    reservation_id: i64,
    operation_id: i64,
    engine_id: String,
    docker_root_digest: String,
    runner_container_id: String,
    dind_container_id: String,
    runner_stdin_open: bool,
    jit_withheld: bool,
}

impl BootstrapStartReceipt {
    pub(crate) const fn reservation_id(&self) -> i64 {
        self.reservation_id
    }

    pub(crate) const fn operation_id(&self) -> i64 {
        self.operation_id
    }

    pub(crate) fn engine_id(&self) -> &str {
        &self.engine_id
    }

    pub(crate) fn docker_root_digest(&self) -> &str {
        &self.docker_root_digest
    }

    pub(crate) fn runner_container_id(&self) -> &str {
        &self.runner_container_id
    }

    pub(crate) fn dind_container_id(&self) -> &str {
        &self.dind_container_id
    }

    pub(crate) const fn runner_stdin_open(&self) -> bool {
        self.runner_stdin_open
    }

    pub(crate) const fn jit_withheld(&self) -> bool {
        self.jit_withheld
    }

    #[cfg(test)]
    pub(crate) fn for_test(claim: &crate::journal::BootstrapStartClaim) -> Self {
        Self {
            reservation_id: claim.reservation_id(),
            operation_id: claim.operation_id(),
            engine_id: claim.engine_id().to_owned(),
            docker_root_digest: claim.docker_root_digest().to_owned(),
            runner_container_id: claim.runner_container_id().to_owned(),
            dind_container_id: claim.dind_container_id().to_owned(),
            runner_stdin_open: true,
            jit_withheld: true,
        }
    }
}
