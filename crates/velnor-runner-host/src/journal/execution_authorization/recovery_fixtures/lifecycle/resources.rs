// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::journal::StorageRole;
use crate::launch::bootstrap::{
    BootstrapContainerRole, BootstrapStartReceipt, CreatedProofFixture, StorageObservationFixture,
    VerifiedBootstrapContainerCreated, VerifiedCreatedStorageObject, VerifiedStorageNetworkCreated,
};
use crate::worker::WorkerIdentityNames;
use crate::worker::storage_initialization::request_result::parse_ready;
use crate::worker::storage_initialization::{
    InitializerFixture, StorageInitializationImage, StorageInitializationLimits,
    VerifiedStorageInitializerAwaitingHandoff, VerifiedStorageInitializerResult,
    create_response_evidence, initializer_created_for_test, initializer_removed_for_test,
    initializer_started_for_test,
};
use bollard::models::ContainerCreateResponse;

use crate::journal::VerifiedMetadataInitializationHandoff;

use super::super::TestResult;
use super::support::ready_json;
use super::{Fixture, InitializationRecord};

impl Fixture {
    pub(super) async fn record_resources(
        &self,
        reservation_id: i64,
        observation: &StorageObservationFixture,
        runner_name: &str,
        runner_container_id: &str,
        dind_container_id: &str,
    ) -> TestResult<(InitializationRecord, BootstrapStartReceipt)> {
        let budget = observation.budget;
        let objects = self.record_storage_objects(reservation_id).await?;
        self.record_storage_network(reservation_id).await?;
        let initialization = self
            .record_initialization(reservation_id, observation, objects)
            .await?;
        let names =
            WorkerIdentityNames::from_nonce(runner_name.strip_prefix('v').ok_or("runner nonce")?)?;
        let created = CreatedProofFixture {
            images: observation.images(),
            names: &names,
            connection_id: self.scope.connection_id().as_str(),
            budget,
            dind_container_id,
        };
        let started = self
            .record_bootstrap(
                reservation_id,
                runner_container_id,
                dind_container_id,
                &initialization.held,
                &created,
            )
            .await?;
        Ok((initialization, started))
    }

    pub(super) async fn record_storage_objects(
        &self,
        reservation_id: i64,
    ) -> TestResult<Vec<VerifiedCreatedStorageObject>> {
        let mut objects = Vec::new();
        for role in [
            StorageRole::SharedRun,
            StorageRole::RunnerHome,
            StorageRole::RunnerWork,
            StorageRole::DindData,
            StorageRole::EngineMetadata,
        ] {
            let claim = self
                .scope
                .claim_storage_object_create(reservation_id, role)
                .await?
                .ok_or("storage object claim")?;
            let proof = VerifiedCreatedStorageObject::verified_for_test(
                self.scope.connection_id().as_str(),
                &claim,
            )?;
            self.scope
                .record_storage_object_created(&claim, &proof)
                .await?;
            objects.push(proof);
        }
        Ok(objects)
    }

    pub(super) async fn record_storage_network(&self, reservation_id: i64) -> TestResult {
        let network = self
            .scope
            .claim_storage_network_create(reservation_id)
            .await?
            .ok_or("network claim")?;
        let proof =
            VerifiedStorageNetworkCreated::for_test(&network, &format!("e{reservation_id:063x}"))?;
        self.scope
            .record_storage_network_created(&network, &proof)
            .await?;
        Ok(())
    }

    pub(super) async fn record_initialization(
        &self,
        reservation_id: i64,
        observation: &StorageObservationFixture,
        objects: Vec<VerifiedCreatedStorageObject>,
    ) -> TestResult<InitializationRecord> {
        let metadata = objects
            .iter()
            .find(|object| object.role() == StorageRole::EngineMetadata)
            .ok_or("metadata object")?;
        let image = StorageInitializationImage::from_verified_release(observation.images())?;
        let limits = StorageInitializationLimits::from_reserved_budget(
            observation.budget,
            500,
            64 << 20,
            16,
        )?;
        let fixture = InitializerFixture {
            image: &image,
            limits,
        };
        let claim = self
            .scope
            .claim_storage_initialization_v2(reservation_id, &image, limits, metadata)
            .await?
            .ok_or("initialization claim")?;
        self.scope
            .record_storage_initializer_create_dispatched(&claim)
            .await?;
        self.scope
            .record_storage_initializer_create_response_received(&claim)
            .await?;
        let helper_id = format!("e{reservation_id:063x}");
        let response = create_response_evidence(
            &claim,
            &ContainerCreateResponse {
                id: helper_id.clone(),
                warnings: Vec::new(),
            },
        )
        .ok_or("create response")?;
        self.scope
            .record_storage_initializer_create_response(&claim, &response)
            .await?;
        let created = initializer_created_for_test(&claim, &fixture, &helper_id)?;
        self.scope
            .record_storage_initializer_created(&claim, &created)
            .await?;
        let start = self
            .scope
            .claim_storage_initializer_start(reservation_id)
            .await?
            .ok_or("initialization start claim")?;
        let started = initializer_started_for_test(&start, &fixture, &helper_id)?;
        self.scope
            .record_storage_initializer_started(&start, &started)
            .await?;
        let observed = parse_ready(
            start.operation_key(),
            ready_json(start.operation_key()).as_bytes(),
        )?;
        let result = VerifiedStorageInitializerResult::after_validated_result(&start, &observed)?;
        self.scope
            .record_storage_initializer_result_v2(&start, &observed, &result)
            .await?;
        let awaiting = VerifiedStorageInitializerAwaitingHandoff::after_ready(
            self.scope.connection_id().as_str(),
            &start,
            &started,
            &result,
        )?;
        let held = self
            .scope
            .record_storage_initializer_ready_held(&start, &awaiting)
            .await?;
        Ok(InitializationRecord {
            claim,
            observed,
            held,
            objects,
        })
    }

    pub(super) async fn record_bootstrap(
        &self,
        reservation_id: i64,
        runner_container_id: &str,
        dind_container_id: &str,
        held: &VerifiedMetadataInitializationHandoff,
        created: &CreatedProofFixture<'_>,
    ) -> TestResult<BootstrapStartReceipt> {
        for (role, container_id) in [
            (BootstrapContainerRole::Runner, runner_container_id),
            (BootstrapContainerRole::Dind, dind_container_id),
        ] {
            let claim = self
                .scope
                .claim_bootstrap_container_create(reservation_id, role)
                .await?
                .ok_or("container create claim")?;
            let proof = VerifiedBootstrapContainerCreated::for_test(&claim, container_id, created)?;
            self.scope
                .record_bootstrap_container_created(&claim, &proof)
                .await?;
        }
        let start = self
            .scope
            .claim_bootstrap_start(reservation_id)
            .await?
            .ok_or("bootstrap start claim")?;
        let (started, mounts) = BootstrapStartReceipt::started_for_test(held, &start)?;
        self.scope
            .record_bootstrap_started(&start, &started)
            .await?;
        self.scope
            .record_storage_initializer_pair_mounted(held, &mounts)
            .await?;
        let removal = self
            .scope
            .claim_storage_initializer_removal(reservation_id)
            .await?
            .ok_or("initialization removal claim")?;
        let removed =
            initializer_removed_for_test(&removal, removal.helper_id().ok_or("helper id")?)?;
        self.scope
            .record_storage_initializer_removed(&removal, &removed)
            .await?;
        Ok(started)
    }
}
