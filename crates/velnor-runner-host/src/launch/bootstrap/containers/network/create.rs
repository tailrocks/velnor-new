// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use bollard::Docker;
use bollard::models::NetworkCreateRequest;

use crate::error::HostError;
use crate::journal::{ConnectionJournal, StorageNetworkCreateClaim};
use crate::launch::SelectedEngineContext;

use super::{
    REQUEST_TIMEOUT, VerifiedStorageNetworkCreated, inspect_network, request, valid_network_id,
    validate_claim, verify_engine,
};

const NETWORK_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) async fn create_owned_network(
    docker: &Docker,
    journal: &ConnectionJournal,
    engine: &SelectedEngineContext,
    reservation_id: i64,
) -> Result<crate::journal::RecordedStorageNetwork, HostError> {
    let Some(claim) = journal.claim_storage_network_create(reservation_id).await? else {
        return Err(HostError::Journal);
    };
    let deadline = Instant::now() + NETWORK_TIMEOUT;
    let result = create_claimed(docker, journal, engine, &claim, deadline).await;
    if result.is_err() {
        let _marked = tokio::time::timeout(
            REQUEST_TIMEOUT,
            journal.mark_storage_network_create_uncertain(&claim),
        )
        .await;
    }
    result
}

async fn create_claimed(
    docker: &Docker,
    journal: &ConnectionJournal,
    engine: &SelectedEngineContext,
    claim: &StorageNetworkCreateClaim,
    deadline: Instant,
) -> Result<crate::journal::RecordedStorageNetwork, HostError> {
    validate_claim(claim, engine)?;
    verify_engine(
        docker,
        engine,
        claim.engine_id(),
        claim.docker_root_digest(),
        deadline,
    )
    .await?;
    if inspect_network(docker, claim.network_name(), deadline)
        .await?
        .is_some()
    {
        return Err(HostError::Ownership);
    }
    verify_engine(
        docker,
        engine,
        claim.engine_id(),
        claim.docker_root_digest(),
        deadline,
    )
    .await?;
    let response = request(
        deadline,
        docker.create_network(network_create_request(claim)),
    )
    .await?
    .map_err(|_| HostError::Docker)?;
    if !response.warning.is_empty() || !valid_network_id(&response.id) {
        return Err(HostError::Docker);
    }
    verify_engine(
        docker,
        engine,
        claim.engine_id(),
        claim.docker_root_digest(),
        deadline,
    )
    .await?;
    let inspected = inspect_network(docker, claim.network_name(), deadline)
        .await?
        .ok_or(HostError::Docker)?;
    let proof = VerifiedStorageNetworkCreated::verified(claim, response.id, &inspected)?;
    verify_engine(
        docker,
        engine,
        claim.engine_id(),
        claim.docker_root_digest(),
        deadline,
    )
    .await?;
    journal.record_storage_network_created(claim, &proof).await
}

fn network_create_request(claim: &StorageNetworkCreateClaim) -> NetworkCreateRequest {
    NetworkCreateRequest {
        name: claim.network_name().to_owned(),
        driver: Some("bridge".to_owned()),
        scope: Some("local".to_owned()),
        internal: Some(false),
        attachable: Some(false),
        ingress: Some(false),
        enable_ipv4: Some(true),
        enable_ipv6: Some(false),
        labels: Some(
            claim
                .labels()
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        ),
        ..Default::default()
    }
}
