// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod observations;

use super::VerifiedStorageResourceBinding;
use crate::{
    error::HostError,
    journal::{ConnectionJournal, EngineContext, StorageProvisioningPlan},
    launch::{
        SelectedEngineContext, StartObservationWitness, VerifiedWorkerImages,
        bootstrap::{
            containers::VerifiedCreatedStorageObject,
            storage::observation::{
                ObservationInput, assemble_observed_binding, validate_observations,
            },
        },
    },
    worker::storage_initialization::VerifiedStorageInitializationReady,
};

pub(crate) struct StorageObservationFixture {
    pub(crate) budget: crate::worker::ResourceBudget,
    engine: SelectedEngineContext,
    images: VerifiedWorkerImages,
    witness: StartObservationWitness,
}

impl StorageObservationFixture {
    pub(crate) fn images(&self) -> &VerifiedWorkerImages {
        &self.images
    }

    pub(crate) fn engine(&self) -> &SelectedEngineContext {
        &self.engine
    }

    pub(crate) fn for_test(
        engine_id: &str,
        root_digest: &str,
        permit: &crate::launch::StartPermit,
    ) -> Result<Self, HostError> {
        let selection = EngineContext {
            engine_id: engine_id.to_owned(),
            endpoint: "unix:///docker.sock".to_owned(),
            platform: "linux/amd64".to_owned(),
        };
        let engine = SelectedEngineContext::capture(
            &selection,
            &bollard::models::SystemInfo {
                id: Some(engine_id.to_owned()),
                os_type: Some("linux".to_owned()),
                architecture: Some("x86_64".to_owned()),
                docker_root_dir: Some("/var/lib/docker".to_owned()),
                ..bollard::models::SystemInfo::default()
            },
        )?;
        if engine.docker_root_digest() != root_digest {
            return Err(HostError::Identity);
        }
        let images = VerifiedWorkerImages::for_test(
            &engine,
            &"1".repeat(40),
            "sha256:2222222222222222222222222222222222222222222222222222222222222222",
            "sha256:2222222222222222222222222222222222222222222222222222222222222222",
        )?;
        Ok(Self {
            budget: permit.resource_budget(),
            engine,
            images,
            witness: permit.observation_witness(),
        })
    }
}

pub(crate) fn storage_resource_binding_for_test(
    plan: &StorageProvisioningPlan,
    journal: &ConnectionJournal,
    fixture: &StorageObservationFixture,
    objects: &[VerifiedCreatedStorageObject],
    initialization: &VerifiedStorageInitializationReady,
    runner_container_id: &str,
    dind_container_id: &str,
) -> Result<VerifiedStorageResourceBinding, HostError> {
    let (engine, images, witness) = (&fixture.engine, &fixture.images, &fixture.witness);
    let runner = observations::self_storage(
        plan,
        fixture.budget,
        witness,
        velnor_resource_probe::worker_binding::WorkerRole::Runner,
        runner_container_id,
    )?;
    let dind = observations::self_storage(
        plan,
        fixture.budget,
        witness,
        velnor_resource_probe::worker_binding::WorkerRole::Dind,
        dind_container_id,
    )?;
    let owned = observations::owned_cgroups(
        plan,
        fixture.budget,
        witness,
        &runner,
        &dind,
        runner_container_id,
        dind_container_id,
    )?;
    let input = ObservationInput {
        plan,
        journal,
        engine,
        images,
        witness,
        runner_container_id,
        dind_container_id,
        runner: &runner,
        dind: &dind,
        owned: &owned,
    };
    let facts = validate_observations(&input)?;
    let cleanup_observer_binding =
        super::cleanup::cleanup_binding_for_test(&super::cleanup::CleanupFixtureInput {
            journal,
            engine,
            images,
            plan,
            owned: &owned,
            attachments: &facts.attachments,
            initialization,
            objects,
            runner_container_id,
            dind_container_id,
        })?;
    let binding = assemble_observed_binding(&input, facts, cleanup_observer_binding)?;
    super::super::validation::validate_storage_resource_binding(&binding)?;
    Ok(binding)
}
