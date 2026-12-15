// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use bollard::container::AttachContainerResults;
use bollard::query_parameters::StartContainerOptions;

use super::super::{
    BootstrapContainerRole, BootstrapStartReceipt, VerifiedBootstrapContainerCreated,
    VerifiedBootstrapMountHandoff,
};
use super::spec::create_spec;
use crate::error::HostError;
use crate::journal::ConnectionJournal;
mod attach;
use attach::attach_runner;
mod helpers;
use super::{PairCreate, PairStartFailure, StartedBootstrapPair, fixed_mounts};
pub(in crate::launch::bootstrap) use helpers::create_spec_sha256;
use helpers::require_worker_runtime_id;

mod inputs;
use inputs::validate_pair_inputs;
mod context;
pub(crate) use context::BootstrapPairInput;
use context::PairCreateContext;
pub(crate) use context::PairStartContext;
#[cfg(test)]
mod created_fixture;
#[cfg(test)]
pub(crate) use created_fixture::{CreatedProofFixture, created_for_test};
mod mounts;
#[cfg(test)]
pub(crate) use mounts::started_for_test;
use mounts::{create_handoff, inspect_volume_mounts};
mod terminal_response;

const PAIR_TIMEOUT: Duration = Duration::from_secs(90);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) async fn start_bootstrap_pair(
    input: BootstrapPairInput<'_>,
) -> Result<StartedBootstrapPair, PairStartFailure> {
    let BootstrapPairInput {
        prepared,
        network,
        metadata,
        pending_initialization,
        docker,
        journal,
        engine,
        images,
    } = input;
    let (reservation_id, names) = validate_pair_inputs(
        prepared,
        network,
        metadata,
        pending_initialization,
        journal,
        engine,
        images,
    )
    .map_err(PairStartFailure::before_attach)?;
    let runner_mounts = fixed_mounts(&names, BootstrapContainerRole::Runner)
        .map_err(PairStartFailure::before_attach)?;
    let dind_mounts = fixed_mounts(&names, BootstrapContainerRole::Dind)
        .map_err(PairStartFailure::before_attach)?;
    let deadline = Instant::now() + PAIR_TIMEOUT;
    let create_context = PairCreateContext {
        prepared,
        docker,
        journal,
        engine,
        images,
        names: &names,
        deadline,
    };
    let (dind_id, runner_id) = create_pair_containers(&create_context, network)
        .await
        .map_err(PairStartFailure::before_attach)?;
    let start_claim = request(deadline, journal.claim_bootstrap_start(reservation_id))
        .await
        .map_err(PairStartFailure::before_attach)?
        .map_err(PairStartFailure::before_attach)?
        .ok_or_else(|| PairStartFailure::before_attach(HostError::Journal))?;
    if start_claim.runner_container_id() != runner_id
        || start_claim.dind_container_id() != dind_id
        || start_claim.engine_id() != engine.engine_id()
        || start_claim.docker_root_digest() != engine.docker_root_digest()
    {
        mark_start_uncertain(journal, &start_claim).await;
        return Err(PairStartFailure::before_attach(HostError::Identity));
    }
    let attached = match attach_runner(docker, &runner_id, deadline).await {
        Ok(attached) => attached,
        Err(error) => {
            mark_start_uncertain(journal, &start_claim).await;
            return Err(PairStartFailure::before_attach(error));
        }
    };
    start_attached_pair(
        &PairStartContext::new(docker, journal, engine, images, metadata, deadline),
        start_claim,
        attached,
        &runner_mounts,
        &dind_mounts,
    )
    .await
}

pub(crate) fn verify_pre_jit_created(
    inspected: &bollard::models::ContainerInspectResponse,
    expected_id: &str,
    expected_name: &str,
    spec: &PairCreate,
    image: &bollard::models::ImageConfig,
) -> Result<(), HostError> {
    verify::verify_observed_spec(inspected, expected_id, expected_name, spec, image)
}

async fn create_pair_containers(
    context: &PairCreateContext<'_>,
    network: &crate::journal::RecordedStorageNetwork,
) -> Result<(String, String), HostError> {
    let dind_id = create_one(
        BootstrapContainerRole::Dind,
        network.network_name(),
        context,
    )
    .await?;
    let runner_network = format!("container:{dind_id}");
    let runner_id = create_one(BootstrapContainerRole::Runner, &runner_network, context).await?;
    Ok((dind_id, runner_id))
}

pub(super) async fn start_attached_pair(
    context: &PairStartContext<'_>,
    claim: crate::journal::BootstrapStartClaim,
    attached: AttachContainerResults,
    runner_mounts: &[bollard::models::Mount],
    dind_mounts: &[bollard::models::Mount],
) -> Result<StartedBootstrapPair, PairStartFailure> {
    match start_pair(context, &claim, runner_mounts, dind_mounts).await {
        Ok((receipt, mount_handoff)) => Ok(StartedBootstrapPair {
            receipt,
            mount_handoff,
            stdin: attached.input,
            output: Some(attached.output),
            stdin_open: true,
            jit_withheld: true,
            delivery_attempted: false,
            delivery_succeeded: false,
        }),
        Err(error) => {
            mark_start_uncertain(context.journal, &claim).await;
            Err(PairStartFailure::after_attach(error, claim, attached))
        }
    }
}

async fn mark_start_uncertain(
    journal: &ConnectionJournal,
    claim: &crate::journal::BootstrapStartClaim,
) {
    let _marked = tokio::time::timeout(
        REQUEST_TIMEOUT,
        journal.mark_bootstrap_start_uncertain(claim),
    )
    .await;
}

async fn create_one(
    role: BootstrapContainerRole,
    network_mode: &str,
    context: &PairCreateContext<'_>,
) -> Result<String, HostError> {
    let Some(claim) = request(
        context.deadline,
        context
            .journal
            .claim_bootstrap_container_create(context.prepared.acquired().reservation_id(), role),
    )
    .await??
    else {
        return Err(HostError::Journal);
    };
    let result = async {
        if claim.operation_id() != context.prepared.acquired().intent_id()
            || claim.engine_id() != context.engine.engine_id()
            || claim.docker_root_digest() != context.engine.docker_root_digest()
        {
            return Err(HostError::Identity);
        }
        let spec_context = super::spec::PairSpecContext {
            plan: claim.storage_plan(),
            names: context.names,
            connection_id: context.journal.connection_id().as_str(),
            budget: context.prepared.acquired().resource_budget(),
        };
        let spec = create_spec(
            role,
            claim.container_name(),
            network_mode.to_owned(),
            context.images,
            &spec_context,
        )?;
        let image_runtime_id = spec.config.image.as_deref().ok_or(HostError::Identity)?;
        let spec_sha256 = create_spec_sha256(&spec)?;
        request(
            context.deadline,
            context.journal.record_pre_jit_create_spec(
                &claim,
                context.prepared.acquired().resource_budget(),
                image_runtime_id,
                context.images.source_sha(),
                &spec_sha256,
            ),
        )
        .await??;
        create_claimed(context, &claim, &spec).await
    }
    .await;
    if result.is_err() {
        let _marked = tokio::time::timeout(
            REQUEST_TIMEOUT,
            context
                .journal
                .mark_bootstrap_container_create_uncertain(&claim),
        )
        .await;
    }
    result
}

async fn create_claimed(
    context: &PairCreateContext<'_>,
    claim: &crate::journal::BootstrapContainerCreateClaim,
    spec: &PairCreate,
) -> Result<String, HostError> {
    request(
        context.deadline,
        context
            .images
            .verify_for_engine(context.docker, context.engine),
    )
    .await??;
    if inspect(context.docker, claim.container_name(), context.deadline)
        .await?
        .is_some()
    {
        return Err(HostError::Ownership);
    }
    request(
        context.deadline,
        context
            .images
            .verify_for_engine(context.docker, context.engine),
    )
    .await??;
    let image_reference = spec.config.image.as_deref().ok_or(HostError::Identity)?;
    let image = request(
        context.deadline,
        context.docker.inspect_image(
            image_reference,
            None::<bollard::query_parameters::InspectImageOptions>,
        ),
    )
    .await?
    .map_err(|_| HostError::Docker)?;
    require_worker_runtime_id(image.id.as_deref(), claim.role(), context.images)?;
    let image_config = image.config.ok_or(HostError::Identity)?;
    let create_result = request(
        context.deadline,
        context
            .docker
            .create_container(Some(spec.options.clone()), spec.config.clone()),
    )
    .await?;
    let created = match create_result {
        Ok(created) => created,
        Err(error) => {
            terminal_response::record_terminal_create_response(context.journal, claim, error).await;
            return Err(HostError::Docker);
        }
    };
    if !valid_resource_id(&created.id) {
        return Err(HostError::Docker);
    }
    request(
        context.deadline,
        context
            .images
            .verify_for_engine(context.docker, context.engine),
    )
    .await??;
    let inspected = inspect(context.docker, &created.id, context.deadline)
        .await?
        .ok_or(HostError::Docker)?;
    let proof = verified_created(&inspected, &created.id, claim, spec, &image_config)?;
    request(
        context.deadline,
        context
            .journal
            .record_bootstrap_container_created(claim, &proof),
    )
    .await??;
    Ok(created.id)
}

fn verified_created(
    inspected: &bollard::models::ContainerInspectResponse,
    container_id: &str,
    claim: &crate::journal::BootstrapContainerCreateClaim,
    spec: &PairCreate,
    image_config: &bollard::models::ImageConfig,
) -> Result<VerifiedBootstrapContainerCreated, HostError> {
    verify_created(inspected, container_id, claim, spec, image_config)?;
    Ok(VerifiedBootstrapContainerCreated {
        reservation_id: claim.reservation_id(),
        operation_id: claim.operation_id(),
        engine_id: claim.engine_id().to_owned(),
        docker_root_digest: claim.docker_root_digest().to_owned(),
        role: claim.role(),
        container_name: claim.container_name().to_owned(),
        container_id: container_id.to_owned(),
    })
}

fn verify_started(
    inspected: &bollard::models::ContainerInspectResponse,
    container_id: &str,
    mounts: &[bollard::models::Mount],
    role: &str,
) -> Result<String, HostError> {
    if inspected.id.as_deref() != Some(container_id)
        || inspected.state.as_ref().and_then(|state| state.running) != Some(true)
    {
        return Err(HostError::Ownership);
    }
    inspect_volume_mounts(inspected, mounts, role)
}

fn start_receipt(claim: &crate::journal::BootstrapStartClaim) -> BootstrapStartReceipt {
    BootstrapStartReceipt {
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

async fn start_pair(
    context: &PairStartContext<'_>,
    claim: &crate::journal::BootstrapStartClaim,
    runner_mounts: &[bollard::models::Mount],
    dind_mounts: &[bollard::models::Mount],
) -> Result<(BootstrapStartReceipt, VerifiedBootstrapMountHandoff), HostError> {
    let mut digests = Vec::with_capacity(2);
    for (role, container_id, mounts) in [
        ("dind", claim.dind_container_id(), dind_mounts),
        ("runner", claim.runner_container_id(), runner_mounts),
    ] {
        request(
            context.deadline,
            context
                .images
                .verify_for_engine(context.docker, context.engine),
        )
        .await??;
        request(
            context.deadline,
            context
                .docker
                .start_container(container_id, None::<StartContainerOptions>),
        )
        .await?
        .map_err(|_| HostError::Docker)?;
        let inspected = inspect(context.docker, container_id, context.deadline)
            .await?
            .ok_or(HostError::Docker)?;
        digests.push(verify_started(&inspected, container_id, mounts, role)?);
    }
    let proof = start_receipt(claim);
    request(
        context.deadline,
        context.journal.record_bootstrap_started(claim, &proof),
    )
    .await??;
    let runner_digest = digests.get(1).ok_or(HostError::Identity)?;
    let dind_digest = digests.first().ok_or(HostError::Identity)?;
    let handoff = create_handoff(context.metadata, claim, runner_digest, dind_digest)?;
    Ok((proof, handoff))
}

mod verify;
use verify::{inspect, request, valid_resource_id, verify_created};
