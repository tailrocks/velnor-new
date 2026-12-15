// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use backing::{apply_backing_capacity, root_backing_mappings, validate_owned_sample};
pub use capacity::observed_cgroups;
use capacity::{instance_binding_digest, observed_roles};
pub(crate) use worker::MeasuredAttachment;
use worker::{probe_attachment, validate_guest_identity, validate_plan, worker_attachments};

use crate::{
    error::HostError,
    journal::{ConnectionJournal, StorageObserver, StorageProvisioningPlan},
    launch::{
        SelectedEngineContext, StartObservationWitness, VerifiedWorkerImages,
        bootstrap::{
            ObservedContainerCgroup, ObservedStorageRole, PreparedAcquiredBootstrap,
            StartedBootstrapPair, VerifiedStorageResourceBinding,
            storage::VerifiedRootBackingMapping,
        },
        resource_probe::{
            ImageProvider, OwnedCgroupSubjects, OwnedContainerSubjects, VerifiedOwnedCgroups,
        },
    },
    worker::storage_initialization::VerifiedStorageInitializationReady,
};
use velnor_resource_probe::{
    cleanup_observer_wire::CleanupObserverBinding,
    worker_binding::{OwnedCgroupObservation, SelfStorageObservation},
};

const STORAGE_OBSERVATION_TIMEOUT: Duration = Duration::from_secs(45);

#[path = "backing.rs"]
mod backing;
#[path = "capacity.rs"]
mod capacity;
#[path = "cleanup_witness.rs"]
mod cleanup_witness;
#[cfg(test)]
pub(crate) use cleanup_witness::{CleanupInputs, cleanup_binding_from_inspections};
#[path = "worker.rs"]
mod worker;

fn admission_witness_is_fresh(
    observation: &StartObservationWitness,
    engine_id: &str,
    docker_root_digest: &str,
    admission_sample_generation_id: &str,
) -> bool {
    observation.is_fresh_for_admission(
        engine_id,
        docker_root_digest,
        admission_sample_generation_id,
    )
}

pub(crate) async fn observe_storage_resources<P: ImageProvider>(
    context: &super::StorageObservationContext<'_, P>,
    prepared: &PreparedAcquiredBootstrap,
    started: &StartedBootstrapPair,
    initialization: &VerifiedStorageInitializationReady,
) -> Result<VerifiedStorageResourceBinding, HostError> {
    let deadline = Instant::now() + STORAGE_OBSERVATION_TIMEOUT;
    validate_started_identity(context, prepared, started)?;
    let plan = load_plan(context, prepared).await?;
    let run = ObservationRun {
        context,
        started,
        witness: prepared.acquired().observation(),
        deadline,
    };
    let workers = observe_workers(&run).await?;
    let owned = observe_owned_cgroups(&run, &workers).await?;
    let input = ObservationInput {
        plan: &plan,
        journal: context.journal,
        engine: context.engine,
        images: context.images,
        witness: prepared.acquired().observation(),
        runner_container_id: started.runner_container_id(),
        dind_container_id: started.dind_container_id(),
        runner: workers.runner.observation(),
        dind: workers.dind.observation(),
        owned: owned.observation(),
    };
    let facts = validate_observations(&input)?;
    let cleanup_context = cleanup_witness::CleanupObservationContext {
        docker: context.docker,
        journal: context.journal,
        engine: context.engine,
        images: context.images,
        prepared,
        initialization,
    };
    let cleanup_observer_binding = cleanup_witness::capture_cleanup_binding(
        &cleanup_context,
        started.runner_container_id(),
        started.dind_container_id(),
        &plan,
        owned.observation(),
        &facts.attachments,
        deadline,
    )
    .await?;
    let binding = assemble_observed_binding(&input, facts, cleanup_observer_binding)?;
    let runner_finished =
        super::finish_worker_storage_observation(context, workers.runner, deadline).await;
    let dind_finished =
        super::finish_worker_storage_observation(context, workers.dind, deadline).await;
    runner_finished?;
    dind_finished?;
    super::super::validation::validate_storage_resource_binding(&binding)?;
    Ok(binding)
}

struct ObservationRun<'a, P: ImageProvider> {
    context: &'a super::StorageObservationContext<'a, P>,
    started: &'a StartedBootstrapPair,
    witness: &'a StartObservationWitness,
    deadline: Instant,
}

struct WorkerObservations {
    runner: super::VerifiedWorkerStorageObservation,
    dind: super::VerifiedWorkerStorageObservation,
}

pub(crate) struct ObservationInput<'a> {
    pub(crate) plan: &'a StorageProvisioningPlan,
    pub(crate) journal: &'a ConnectionJournal,
    pub(crate) engine: &'a SelectedEngineContext,
    pub(crate) images: &'a VerifiedWorkerImages,
    pub(crate) witness: &'a StartObservationWitness,
    pub(crate) runner_container_id: &'a str,
    pub(crate) dind_container_id: &'a str,
    pub(crate) runner: &'a SelfStorageObservation,
    pub(crate) dind: &'a SelfStorageObservation,
    pub(crate) owned: &'a OwnedCgroupObservation,
}

pub(crate) struct ValidatedObservations {
    pub(crate) roles: Vec<ObservedStorageRole>,
    pub(crate) attachments: Vec<MeasuredAttachment>,
    pub(crate) root_backings: Vec<VerifiedRootBackingMapping>,
    pub(crate) cgroups: Vec<ObservedContainerCgroup>,
}

fn validate_started_identity<P: ImageProvider>(
    context: &super::StorageObservationContext<'_, P>,
    prepared: &PreparedAcquiredBootstrap,
    started: &StartedBootstrapPair,
) -> Result<(), HostError> {
    let acquired = prepared.acquired();
    let receipt = started.receipt();
    if !started.runner_stdin_open()
        || !started.jit_withheld()
        || receipt.reservation_id() != acquired.reservation_id()
        || receipt.operation_id() != acquired.intent_id()
        || receipt.engine_id() != context.engine.engine_id()
        || receipt.docker_root_digest() != context.engine.docker_root_digest()
        || !context.engine.matches_images(context.images)
        || !admission_witness_is_fresh(
            acquired.observation(),
            context.engine.engine_id(),
            context.engine.docker_root_digest(),
            acquired.sample_generation_id(),
        )
    {
        return Err(HostError::Identity);
    }
    Ok(())
}

async fn load_plan<P: ImageProvider>(
    context: &super::StorageObservationContext<'_, P>,
    prepared: &PreparedAcquiredBootstrap,
) -> Result<StorageProvisioningPlan, HostError> {
    let acquired = prepared.acquired();
    let plan = context
        .journal
        .storage_provisioning_plan(acquired.reservation_id())
        .await?
        .ok_or(HostError::Identity)?;
    validate_plan(
        &plan,
        acquired.reservation_id(),
        acquired.intent_id(),
        acquired.sample_generation_id(),
        context.engine,
    )?;
    Ok(plan)
}

async fn observe_workers<P: ImageProvider>(
    run: &ObservationRun<'_, P>,
) -> Result<WorkerObservations, HostError> {
    let runner = super::observe_worker_storage(
        run.context,
        run.started.runner_container_id(),
        velnor_resource_probe::worker_binding::WorkerRole::Runner,
        run.deadline,
    )
    .await?;
    let dind = super::observe_worker_storage(
        run.context,
        run.started.dind_container_id(),
        velnor_resource_probe::worker_binding::WorkerRole::Dind,
        run.deadline,
    )
    .await?;
    validate_guest_identity(
        runner.observation(),
        dind.observation(),
        run.witness.storage_mount().guest_boot_id(),
    )?;
    Ok(WorkerObservations { runner, dind })
}

async fn observe_owned_cgroups<P: ImageProvider>(
    run: &ObservationRun<'_, P>,
    workers: &WorkerObservations,
) -> Result<VerifiedOwnedCgroups, HostError> {
    let subjects = OwnedCgroupSubjects::new(
        container_subject(run.started.runner_container_id(), &workers.runner)?,
        container_subject(run.started.dind_container_id(), &workers.dind)?,
    )?;
    let owned = Box::pin(
        crate::launch::resource_probe::observe_owned_cgroups_with_provider(
            run.context.docker,
            run.context.host_journal,
            run.context.provider,
            &subjects,
        ),
    )
    .await?;
    if owned.engine_id() != run.context.engine.engine_id()
        || owned.docker_root_digest() != run.context.engine.docker_root_digest()
        || owned.cleanup().operation_id() != owned.operation_id()
        || owned.cleanup().engine_id() != run.context.engine.engine_id()
        || owned.cleanup().docker_root_digest() != run.context.engine.docker_root_digest()
        || owned.cleanup().container_id().is_empty()
    {
        return Err(HostError::Ownership);
    }
    validate_owned_sample(owned.observation(), run.witness, run.context.engine)?;
    Ok(owned)
}

fn container_subject(
    container_id: &str,
    worker: &super::VerifiedWorkerStorageObservation,
) -> Result<crate::launch::resource_probe::OwnedContainerSubjects, HostError> {
    OwnedContainerSubjects::new(
        container_id.to_owned(),
        worker.init_host_pid(),
        worker.observation().init_start_ticks,
        worker.helper_host_pid(),
        worker.observation().process_start_ticks,
    )
}

pub(crate) fn validate_observations(
    input: &ObservationInput<'_>,
) -> Result<ValidatedObservations, HostError> {
    if !input.engine.matches_images(input.images)
        || !admission_witness_is_fresh(
            input.witness,
            input.engine.engine_id(),
            input.engine.docker_root_digest(),
            input.plan.sample_generation_id(),
        )
    {
        return Err(HostError::Ownership);
    }
    validate_plan(
        input.plan,
        input.plan.reservation_id(),
        input.plan.operation_id(),
        input.plan.sample_generation_id(),
        input.engine,
    )?;
    validate_guest_identity(
        input.runner,
        input.dind,
        input.witness.storage_mount().guest_boot_id(),
    )?;
    validate_owned_sample(input.owned, input.witness, input.engine)?;
    let mut measured = worker_attachments(
        input.runner,
        input.runner_container_id,
        StorageObserver::Runner,
        input.engine,
    )?;
    measured.extend(worker_attachments(
        input.dind,
        input.dind_container_id,
        StorageObserver::Dind,
        input.engine,
    )?);
    measured.push(probe_attachment(input.owned, input.engine)?);
    let backing_context = backing::RootBackingContext {
        plan: input.plan,
        journal: input.journal,
        engine: input.engine,
        images: input.images,
        witness: input.witness,
    };
    let root_backings = root_backing_mappings(&backing_context, &measured, input.owned)?;
    apply_backing_capacity(&mut measured, &root_backings, input.owned)?;
    let roles = observed_roles(input.plan, &measured)?;
    let cgroups = observed_cgroups(
        input.runner,
        input.dind,
        input.owned,
        input.runner_container_id,
        input.dind_container_id,
    )?;
    Ok(ValidatedObservations {
        roles,
        attachments: measured,
        root_backings,
        cgroups,
    })
}

pub(crate) fn assemble_observed_binding(
    input: &ObservationInput<'_>,
    facts: ValidatedObservations,
    cleanup_observer_binding: CleanupObserverBinding,
) -> Result<VerifiedStorageResourceBinding, HostError> {
    let boot_id = input.witness.storage_mount().guest_boot_id();
    let binding = VerifiedStorageResourceBinding {
        reservation_id: input.plan.reservation_id(),
        operation_id: input.plan.operation_id(),
        engine_id: input.engine.engine_id().to_owned(),
        docker_root_digest: input.engine.docker_root_digest().to_owned(),
        sample_generation_id: input.plan.sample_generation_id().to_owned(),
        profile_generation_id: input.plan.profile_generation_id().to_owned(),
        profile_digest: input.plan.profile_digest().to_owned(),
        runner_container_id: input.runner_container_id.to_owned(),
        dind_container_id: input.dind_container_id.to_owned(),
        instance_binding_digest: instance_binding_digest(
            input.plan,
            input.runner_container_id,
            input.dind_container_id,
            boot_id,
            input.runner,
            input.dind,
            input.owned,
        )?,
        roles: facts.roles,
        attachments: facts
            .attachments
            .into_iter()
            .map(|item| item.binding)
            .collect(),
        cgroups: facts.cgroups,
        root_backings: facts.root_backings,
        guest_boot_id: boot_id.to_owned(),
        cleanup_observer_binding,
    };
    Ok(binding)
}
