// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::HostError;
use crate::journal::connection::storage::{in_transaction, read_transaction};
use crate::journal::connection::{AssignmentIdentity, AssignmentKey, ConnectionJournal};

use super::{bound_set_id, digest, request_id, validate_scope_identity};

const MAX_REQUESTED_SCAN: i64 = 4_096;

const PRISTINE_RESERVATION: &str = "SELECT r.id FROM physical_attempt_current AS current JOIN physical_attempts AS attempt ON attempt.lineage_id = current.lineage_id AND attempt.generation = current.generation AND attempt.reservation_id = current.reservation_id AND attempt.intent_id = current.intent_id JOIN capacity_reservations AS r ON r.id = current.reservation_id AND r.connection_id = attempt.connection_id JOIN connection_intents AS i ON i.id = r.intent_id AND i.connection_id = r.connection_id JOIN capacity_reservation_provisioning AS p ON p.reservation_id = r.id AND p.operation_id = i.id JOIN capacity_reservation_provisioning_state AS s ON s.reservation_id = r.id WHERE attempt.connection_id = ?1 AND attempt.scale_set_id = ?2 AND attempt.witness_request_id = ?3 AND attempt.binding_digest = ?4 AND r.binding_digest = ?4 AND r.state = 'reserved' AND i.scale_set_id = ?2 AND i.state = 'pending' AND i.cleanup_proven = 0 AND i.assignment_key = r.assignment_key AND i.runner_request_id IS NULL AND i.acquire_attempted = 0 AND i.acquire_resolved = 0 AND i.acquired = 0 AND i.jit_requested = 0 AND i.github_runner_id IS NULL AND i.docker_id IS NULL AND i.dind_id IS NULL AND i.worker_volume IS NULL AND i.launch_phase = 'provisioning_held' AND p.engine_id = r.engine_id AND p.docker_root_digest = r.docker_root_digest AND p.sample_generation_id = r.sample_generation_id AND s.bootstrap_start_state = 'not_requested' AND s.resources_bound = 0 AND s.jit_state = 'not_requested' AND s.publication_state = 'not_requested' AND s.delivery_state = 'not_requested' AND s.storage_cleanup_proven = 0 AND i.runner_name = ('v' || attempt.physical_nonce) AND length(attempt.physical_nonce) = 32 AND attempt.physical_nonce NOT GLOB '*[^0-9a-f]*' AND r.assignment_key = ('v1|' || r.connection_id || '|' || i.scale_set_id || '|remote|6:runner|32:' || attempt.physical_nonce) AND NOT EXISTS (SELECT 1 FROM capacity_reservation_provisioning_objects AS object WHERE object.reservation_id = r.id AND object.create_state != 'unclaimed') AND NOT EXISTS (SELECT 1 FROM capacity_reservation_bootstrap_containers AS container WHERE container.reservation_id = r.id AND (container.create_state != 'unclaimed' OR container.start_state != 'not_requested')) AND NOT EXISTS (SELECT 1 FROM capacity_reservation_storage_initialization AS initialization WHERE initialization.reservation_id = r.id) AND NOT EXISTS (SELECT 1 FROM capacity_reservation_networks AS network WHERE network.reservation_id = r.id AND network.create_state != 'unclaimed')";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RequestedAcquireEvidence {
    Unsent {
        request: AssignmentIdentity,
        reservation_id: i64,
        already_assigned: bool,
    },
    Unknown,
}

struct RequestedRow {
    request_id: i64,
    binding_digest: String,
    source_digest: String,
    source_json: String,
    response_json: Option<String>,
    response_digest: Option<String>,
    started_digest: Option<String>,
    completed_digest: Option<String>,
    dispatched: Option<i64>,
}

impl ConnectionJournal {
    pub(crate) async fn requested_acquire_evidence(
        &self,
    ) -> Result<Vec<RequestedAcquireEvidence>, HostError> {
        let connection_id = self.connection_id().as_str().to_owned();
        let binding_digest = self.binding_digest().to_owned();
        read_transaction(self.journal_ref(), async |connection| {
            self.validate_scope(connection).await?;
            let scale_set_id = bound_set_id(connection, &connection_id).await?;
            let repository_id = repository_id(connection, &connection_id, &binding_digest).await?;
            classify_requested(
                self,
                connection,
                &connection_id,
                scale_set_id,
                &binding_digest,
                repository_id,
            )
            .await
        })
        .await
    }

    pub(crate) async fn commit_acquire_dispatched(
        &self,
        identity: &AssignmentIdentity,
    ) -> Result<bool, HostError> {
        let request_id = request_id(identity, self)?;
        let connection_id = self.connection_id().as_str().to_owned();
        let binding_digest = self.binding_digest().to_owned();
        in_transaction(self.journal_ref(), async |connection| {
            validate_scope_identity(self, connection, identity).await?;
            let changed = connection
                .execute(
                    "UPDATE connection_request_authorizations SET acquire_dispatched = 1 WHERE connection_id = ?1 AND scale_set_id = ?2 AND request_id = ?3 AND binding_digest = ?4 AND acquire_state = 'requested' AND acquire_dispatched = 0 AND acquire_response_json IS NULL AND acquire_response_digest IS NULL",
                    (
                        connection_id.as_str(),
                        identity.scale_set_id(),
                        request_id,
                        binding_digest.as_str(),
                    ),
                )
                .await
                .map_err(|_| HostError::Journal)?;
            Ok(changed == 1)
        })
        .await
    }
}

async fn classify_requested(
    scope: &ConnectionJournal,
    connection: &turso::Connection,
    connection_id: &str,
    scale_set_id: i64,
    binding_digest: &str,
    repository_id: i64,
) -> Result<Vec<RequestedAcquireEvidence>, HostError> {
    let mut rows = connection
        .query(
            "SELECT request_id, binding_digest, source_digest, source_json, acquire_response_json, acquire_response_digest, started_event_digest, completed_event_digest, acquire_dispatched FROM connection_request_authorizations WHERE connection_id = ?1 AND scale_set_id = ?2 AND acquire_state = 'requested' AND acquire_dispatched = 0 ORDER BY request_id LIMIT ?3",
            (connection_id, scale_set_id, MAX_REQUESTED_SCAN),
        )
        .await
        .map_err(|_| HostError::Journal)?;
    let mut evidence = Vec::new();
    while let Some(row) = rows.next().await.map_err(|_| HostError::Journal)? {
        let requested = RequestedRow {
            request_id: row.get(0).map_err(|_| HostError::Journal)?,
            binding_digest: row.get(1).map_err(|_| HostError::Journal)?,
            source_digest: row.get(2).map_err(|_| HostError::Journal)?,
            source_json: row.get(3).map_err(|_| HostError::Journal)?,
            response_json: row.get(4).map_err(|_| HostError::Journal)?,
            response_digest: row.get(5).map_err(|_| HostError::Journal)?,
            started_digest: row.get(6).map_err(|_| HostError::Journal)?,
            completed_digest: row.get(7).map_err(|_| HostError::Journal)?,
            dispatched: row.get(8).map_err(|_| HostError::Journal)?,
        };
        evidence.push(
            classify_row(
                scope,
                connection,
                scale_set_id,
                binding_digest,
                repository_id,
                &requested,
            )
            .await?,
        );
    }
    Ok(evidence)
}

async fn classify_row(
    scope: &ConnectionJournal,
    connection: &turso::Connection,
    scale_set_id: i64,
    binding_digest: &str,
    repository_id: i64,
    row: &RequestedRow,
) -> Result<RequestedAcquireEvidence, HostError> {
    if !row_is_unsent(row, binding_digest) {
        return Ok(RequestedAcquireEvidence::Unknown);
    }
    let Some(reservation_id) = sole_pristine_reservation(
        connection,
        scope.connection_id().as_str(),
        scale_set_id,
        row.request_id,
        binding_digest,
    )
    .await?
    else {
        return Ok(RequestedAcquireEvidence::Unknown);
    };
    let already_assigned =
        match crate::journal::source_authorization::stored_source_already_assigned(
            &row.source_json,
            repository_id,
        ) {
            Ok(assigned) => assigned,
            Err(_) => return Ok(RequestedAcquireEvidence::Unknown),
        };
    let request = AssignmentIdentity::new(
        scope.connection_id(),
        scale_set_id,
        AssignmentKey::AssignedRequest {
            request_id: row.request_id,
        },
    )?;
    Ok(RequestedAcquireEvidence::Unsent {
        request,
        reservation_id,
        already_assigned,
    })
}

fn row_is_unsent(row: &RequestedRow, binding_digest: &str) -> bool {
    row.binding_digest == binding_digest
        && digest(row.source_json.as_bytes()) == row.source_digest
        && row.response_json.is_none()
        && row.response_digest.is_none()
        && row.started_digest.is_none()
        && row.completed_digest.is_none()
        && row.dispatched == Some(0)
}

async fn sole_pristine_reservation(
    connection: &turso::Connection,
    connection_id: &str,
    scale_set_id: i64,
    request_id: i64,
    binding_digest: &str,
) -> Result<Option<i64>, HostError> {
    let mut rows = connection
        .query(
            PRISTINE_RESERVATION,
            (connection_id, scale_set_id, request_id, binding_digest),
        )
        .await
        .map_err(|_| HostError::Journal)?;
    let Some(row) = rows.next().await.map_err(|_| HostError::Journal)? else {
        return Ok(None);
    };
    let reservation_id: i64 = row.get(0).map_err(|_| HostError::Journal)?;
    if rows.next().await.map_err(|_| HostError::Journal)?.is_some() || reservation_id <= 0 {
        Ok(None)
    } else {
        Ok(Some(reservation_id))
    }
}

async fn repository_id(
    connection: &turso::Connection,
    connection_id: &str,
    binding_digest: &str,
) -> Result<i64, HostError> {
    let mut rows = connection
        .query(
            "SELECT identity FROM connection_scopes WHERE connection_id = ?1",
            [connection_id],
        )
        .await
        .map_err(|_| HostError::Journal)?;
    let identity: String = rows
        .next()
        .await
        .map_err(|_| HostError::Journal)?
        .ok_or(HostError::Journal)?
        .get(0)
        .map_err(|_| HostError::Journal)?;
    if digest(identity.as_bytes()) != binding_digest {
        return Err(HostError::Journal);
    }
    let value: serde_json::Value =
        serde_json::from_str(&identity).map_err(|_| HostError::Journal)?;
    value
        .get("repository_id")
        .and_then(serde_json::Value::as_i64)
        .filter(|id| *id > 0)
        .ok_or(HostError::Journal)
}
