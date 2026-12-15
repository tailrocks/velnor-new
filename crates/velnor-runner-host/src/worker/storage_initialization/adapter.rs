// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{future::Future, pin::Pin};

mod claims;
#[cfg(test)]
mod fixture;
mod handoff;
mod initialize;
mod recovery;
use bollard::{
    Docker,
    container::AttachContainerResults,
    models::ContainerInspectResponse,
    query_parameters::{
        AttachContainerOptionsBuilder, RemoveContainerOptionsBuilder, StartContainerOptions,
    },
};
pub(super) use claims::same_start_claim;
use claims::{same_create_claim, verify_claim_image};
#[cfg(test)]
pub(crate) use fixture::{
    InitializerFixture, created_for_test, removed_for_test, started_for_test,
};
pub(crate) use handoff::finish_after_pair_mounts;
pub(crate) use initialize::initialize;
pub(crate) use recovery::recover_absent;
use tokio::time::{Instant, timeout_at};

use crate::{
    docker_client::docker_deadline,
    error::HostError,
    journal::{ConnectionJournal, StorageInitializationClaim},
};

use super::{
    StorageInitializationImage, StorageInitializationLimits,
    proof::{
        StorageInitializerCreateResponse, VerifiedStorageInitializerCreated,
        VerifiedStorageInitializerRemoved, VerifiedStorageInitializerStarted,
    },
    specification,
    verification::{
        container_matches_claim, container_matches_claim_identity, inspect_container,
        inspect_owned_container, verify_engine, verify_image, verify_volumes,
    },
};

async fn bounded_by_deadline<T>(
    deadline: Instant,
    future: Pin<Box<dyn Future<Output = T> + Send + '_>>,
) -> Result<T, HostError> {
    timeout_at(deadline, future)
        .await
        .map_err(|_| HostError::DockerTimeout)
}

fn valid_container_id(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

pub(crate) fn create_response_evidence(
    claim: &StorageInitializationClaim,
    created: &bollard::models::ContainerCreateResponse,
) -> Option<StorageInitializerCreateResponse> {
    valid_container_id(&created.id)
        .then(|| StorageInitializerCreateResponse::after_create_response(claim, &created.id))
}

#[derive(Clone, Copy)]
enum InitializationPhase {
    Create,
    CreateDispatched,
    CreateResponseReceived,
    CreateVerified,
    Start,
    Process,
    Handoff,
}

async fn create(
    docker: &Docker,
    journal: &ConnectionJournal,
    claim: &StorageInitializationClaim,
    image: &StorageInitializationImage,
    limits: StorageInitializationLimits,
    phase: &mut InitializationPhase,
    response_evidence: &mut Option<StorageInitializerCreateResponse>,
) -> Result<VerifiedStorageInitializerCreated, HostError> {
    verify_claim_image(claim, image)?;
    let engine = verify_engine(docker, journal, claim).await?;
    let expected_env = verify_image(docker, claim, &engine).await?;
    verify_volumes(docker, claim).await?;

    let create = specification::specification(
        claim.operation_key(),
        claim.home_volume(),
        claim.work_volume(),
        claim.metadata_volume_name().ok_or(HostError::Identity)?,
        image,
        limits,
    )?;
    if create.options.name.as_deref() != Some(claim.helper_name()) {
        return Err(HostError::Identity);
    }
    verify_engine(docker, journal, claim).await?;
    journal
        .record_storage_initializer_create_dispatched(claim)
        .await?;
    *phase = InitializationPhase::CreateDispatched;
    let response =
        docker_deadline(docker.create_container(Some(create.options), create.config)).await;
    let created = match response {
        Ok(Ok(created)) => {
            *phase = InitializationPhase::CreateResponseReceived;
            created
        }
        Ok(Err(bollard::errors::Error::DockerResponseServerError { .. })) => {
            *phase = InitializationPhase::CreateResponseReceived;
            return Err(HostError::ContainerCreateUncertain);
        }
        _ => return Err(HostError::ContainerCreateUncertain),
    };
    if let Some(evidence) = create_response_evidence(claim, &created) {
        *response_evidence = Some(evidence);
    }
    journal
        .record_storage_initializer_create_response_received(claim)
        .await?;
    if created.id.is_empty() {
        return Err(HostError::ContainerCreateUncertain);
    }
    let response = response_evidence.as_ref().ok_or(HostError::Identity)?;
    if journal
        .record_storage_initializer_create_response(claim, response)
        .await
        .is_err()
    {
        return Err(HostError::ContainerCreateUncertain);
    }
    let Ok(Some(inspected)) = inspect_container(docker, &created.id).await else {
        return Err(HostError::ContainerCreateUncertain);
    };
    let verified = verified_created(&inspected, claim, &created.id, &expected_env)?;
    *phase = InitializationPhase::CreateVerified;
    Ok(verified)
}

fn verified_created(
    inspected: &ContainerInspectResponse,
    claim: &StorageInitializationClaim,
    container_id: &str,
    expected_env: &[String],
) -> Result<VerifiedStorageInitializerCreated, HostError> {
    if !container_matches_claim(inspected, claim, expected_env)
        || inspected.id.as_deref() != Some(container_id)
    {
        return Err(HostError::Ownership);
    }
    Ok(VerifiedStorageInitializerCreated::from_inspection(
        claim,
        container_id,
    ))
}

async fn start(
    docker: &Docker,
    journal: &ConnectionJournal,
    create_claim: &StorageInitializationClaim,
    created: &VerifiedStorageInitializerCreated,
) -> Result<
    (
        StorageInitializationClaim,
        VerifiedStorageInitializerStarted,
        AttachContainerResults,
    ),
    HostError,
> {
    if !same_create_claim(create_claim, created) {
        return Err(HostError::Identity);
    }
    let start_claim = journal
        .claim_storage_initializer_start(create_claim.reservation_id())
        .await?
        .ok_or(HostError::Journal)?;
    let attached = attach_and_verify_created(docker, journal, &start_claim, created).await?;
    let started = start_container_and_record(docker, journal, &start_claim, created).await?;
    Ok((start_claim, started, attached))
}

async fn attach_and_verify_created(
    docker: &Docker,
    journal: &ConnectionJournal,
    claim: &StorageInitializationClaim,
    created: &VerifiedStorageInitializerCreated,
) -> Result<AttachContainerResults, HostError> {
    let options = AttachContainerOptionsBuilder::new()
        .stdin(true)
        .stdout(true)
        .stderr(true)
        .stream(true)
        .build();
    let Ok(Ok(attached)) =
        docker_deadline(docker.attach_container(created.container_id(), Some(options))).await
    else {
        journal
            .mark_storage_initializer_start_uncertain(claim)
            .await?;
        return Err(HostError::ContainerStartUncertain);
    };
    if let Err(error) = verify_engine(docker, journal, claim).await {
        journal
            .mark_storage_initializer_start_uncertain(claim)
            .await?;
        return Err(error);
    }
    let inspected = match inspect_owned_container(docker, claim, created.container_id()).await {
        Ok(inspected) => inspected,
        Err(error) => {
            journal
                .mark_storage_initializer_start_uncertain(claim)
                .await?;
            return Err(error);
        }
    };
    if !inspected.state.as_ref().is_some_and(|state| {
        state.status == Some(bollard::models::ContainerStateStatusEnum::CREATED)
            && state.started_at.as_deref() == Some("0001-01-01T00:00:00Z")
    }) {
        journal
            .mark_storage_initializer_start_uncertain(claim)
            .await?;
        return Err(HostError::Ownership);
    }
    Ok(attached)
}

fn verified_started(
    inspected: &ContainerInspectResponse,
    claim: &StorageInitializationClaim,
    container_id: &str,
) -> Result<VerifiedStorageInitializerStarted, HostError> {
    if !container_matches_claim_identity(inspected, claim, container_id)
        || !inspected.state.as_ref().is_some_and(|state| {
            matches!(
                state.status,
                Some(
                    bollard::models::ContainerStateStatusEnum::RUNNING
                        | bollard::models::ContainerStateStatusEnum::EXITED
                        | bollard::models::ContainerStateStatusEnum::STOPPED
                )
            ) && state
                .started_at
                .as_deref()
                .is_some_and(|s| s != "0001-01-01T00:00:00Z")
        })
    {
        return Err(HostError::ContainerStartUncertain);
    }
    Ok(VerifiedStorageInitializerStarted::from_inspection(
        claim,
        container_id,
    ))
}

async fn start_container_and_record(
    docker: &Docker,
    journal: &ConnectionJournal,
    claim: &StorageInitializationClaim,
    created: &VerifiedStorageInitializerCreated,
) -> Result<VerifiedStorageInitializerStarted, HostError> {
    let Ok(Ok(_)) = docker_deadline(
        docker.start_container(created.container_id(), None::<StartContainerOptions>),
    )
    .await
    else {
        journal
            .mark_storage_initializer_start_uncertain(claim)
            .await?;
        return Err(HostError::ContainerStartUncertain);
    };
    let Ok(Some(inspected)) = inspect_container(docker, created.container_id()).await else {
        journal
            .mark_storage_initializer_start_uncertain(claim)
            .await?;
        return Err(HostError::ContainerStartUncertain);
    };
    let Ok(started) = verified_started(&inspected, claim, created.container_id()) else {
        journal
            .mark_storage_initializer_start_uncertain(claim)
            .await?;
        return Err(HostError::ContainerStartUncertain);
    };
    if let Err(error) = journal
        .record_storage_initializer_started(claim, &started)
        .await
    {
        journal
            .mark_storage_initializer_start_uncertain(claim)
            .await?;
        return Err(error);
    }
    Ok(started)
}

pub(crate) async fn remove(
    docker: &Docker,
    journal: &ConnectionJournal,
    claim: &StorageInitializationClaim,
    started: &VerifiedStorageInitializerStarted,
) -> Result<VerifiedStorageInitializerRemoved, HostError> {
    if !same_start_claim(claim, started) {
        return Err(HostError::Identity);
    }
    let remove_claim = journal
        .claim_storage_initializer_removal(claim.reservation_id())
        .await?
        .ok_or(HostError::Journal)?;
    if let Err(error) = verify_engine(docker, journal, &remove_claim).await {
        journal
            .mark_storage_initializer_removal_uncertain(&remove_claim)
            .await?;
        return Err(error);
    }
    if let Err(error) = inspect_owned_container(docker, &remove_claim, started.container_id()).await
    {
        journal
            .mark_storage_initializer_removal_uncertain(&remove_claim)
            .await?;
        return Err(error);
    }
    let options = RemoveContainerOptionsBuilder::new()
        .force(false)
        .v(false)
        .build();
    let _remove_result =
        docker_deadline(docker.remove_container(started.container_id(), Some(options))).await;
    let remaining = inspect_container(docker, started.container_id()).await;
    let Ok(removed) = remaining.and_then(|remaining| {
        verified_removed(&remove_claim, started.container_id(), remaining.as_ref())
    }) else {
        journal
            .mark_storage_initializer_removal_uncertain(&remove_claim)
            .await?;
        return Err(HostError::Cleanup);
    };
    Ok(removed)
}

fn verified_removed(
    claim: &StorageInitializationClaim,
    container_id: &str,
    remaining: Option<&ContainerInspectResponse>,
) -> Result<VerifiedStorageInitializerRemoved, HostError> {
    if remaining.is_some() {
        return Err(HostError::Cleanup);
    }
    Ok(VerifiedStorageInitializerRemoved::after_absence(
        claim,
        container_id,
    ))
}
