// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use sha2::{Digest, Sha256};

use crate::journal::{ConnectionJournal, Journal, RequestedAcquireEvidence};

use super::TestResult;
use super::fixture::{Case, NEIGHBOR, Seeded};
use crate::launch::steps::scoped::tests::world::World;

pub(super) struct Authorization {
    pub(super) message_id: i64,
    pub(super) state: String,
    pub(super) json: Option<String>,
    pub(super) digest: Option<String>,
    pub(super) fence: Option<i64>,
}

pub(super) async fn rewind(world: &World, request_id: i64, fence: Option<i64>) -> TestResult<()> {
    let connection = world.journal().connection().await?;
    let changed = match fence {
        Some(fence) => {
            connection
                .execute(
                    "UPDATE connection_request_authorizations SET acquire_state = 'requested', acquire_response_json = NULL, acquire_response_digest = NULL, acquire_dispatched = ?1 WHERE request_id = ?2",
                    (fence, request_id),
                )
                .await?
        }
        None => {
            connection
                .execute(
                    "UPDATE connection_request_authorizations SET acquire_state = 'requested', acquire_response_json = NULL, acquire_response_digest = NULL, acquire_dispatched = NULL WHERE request_id = ?1",
                    (request_id,),
                )
                .await?
        }
    };
    if changed == 1 {
        Ok(())
    } else {
        Err("authorization rewind did not update the acquired row".into())
    }
}

pub(super) async fn insert_neighbor(world: &World) -> TestResult<()> {
    let changed = world.journal().connection().await?.execute(
        "INSERT INTO connection_request_authorizations (connection_id, scale_set_id, request_id, message_id, policy_mode, authority_model, binding_digest, source_digest, source_json, acquire_state, acquire_response_json, acquire_response_digest, acquire_dispatched) SELECT connection_id, scale_set_id, ?1, message_id, policy_mode, authority_model, binding_digest, source_digest, source_json, 'requested', NULL, NULL, NULL FROM connection_request_authorizations WHERE request_id = ?2",
        (NEIGHBOR, super::fixture::REQUEST_ID),
    ).await?;
    if changed == 1 {
        Ok(())
    } else {
        Err("neighbor authorization was not inserted".into())
    }
}

pub(super) async fn mark_storage_initialization(world: &World, seeded: &Seeded) -> TestResult<()> {
    let connection = world.journal().connection().await?;
    let trigger = trigger_sql(&connection, "storage_initialization_insert_guard").await?;
    connection
        .execute("DROP TRIGGER storage_initialization_insert_guard", ())
        .await?;
    let image = format!("sha256:{}", "1".repeat(64));
    let source = "2".repeat(40);
    let inserted = connection.execute(
        "INSERT INTO capacity_reservation_storage_initialization (reservation_id, connection_id, operation_id, generation, engine_id, docker_root_digest, image_runtime_id, image_source_sha, nano_cpus, memory_bytes, pids_limit, home_volume, work_volume, helper_name, create_state, start_state, result_state, remove_state, operation_key) SELECT r.id, r.connection_id, r.intent_id, 1, r.engine_id, r.docker_root_digest, ?1, ?2, 500000000, 67108864, 16, home.docker_name, work.docker_name, 'velnor-init-' || CAST(r.intent_id AS TEXT) || '-1', 'requested', 'not_requested', 'not_requested', 'not_requested', CAST(r.intent_id AS TEXT) || '-1' FROM capacity_reservations AS r JOIN capacity_reservation_provisioning_objects AS home ON home.reservation_id = r.id AND home.role = 'runner-home' JOIN capacity_reservation_provisioning_objects AS work ON work.reservation_id = r.id AND work.role = 'runner-work' WHERE r.id = ?3",
        (image.as_str(), source.as_str(), seeded.reservation),
    ).await?;
    connection.execute(&trigger, ()).await?;
    if inserted == 1 {
        Ok(())
    } else {
        Err("storage initialization row was not inserted".into())
    }
}

async fn trigger_sql(connection: &turso::Connection, name: &str) -> TestResult<String> {
    let mut rows = connection
        .query(
            "SELECT sql FROM sqlite_schema WHERE type = 'trigger' AND name = ?1",
            (name,),
        )
        .await?;
    Ok(rows.next().await?.ok_or("trigger missing")?.get(0)?)
}

pub(super) async fn assert_no_evidence(scope: &ConnectionJournal) -> TestResult<()> {
    let evidence = scope.requested_acquire_evidence().await?;
    assert!(evidence.is_empty(), "unexpected evidence {evidence:?}");
    Ok(())
}

pub(super) async fn assert_unknown_only(scope: &ConnectionJournal) -> TestResult<()> {
    let evidence = scope.requested_acquire_evidence().await?;
    assert!(
        matches!(evidence.as_slice(), [RequestedAcquireEvidence::Unknown]),
        "unexpected evidence {evidence:?}"
    );
    Ok(())
}

pub(super) async fn assert_first_unsent(
    scope: &ConnectionJournal,
    seeded: &Seeded,
    assigned: bool,
) -> TestResult<()> {
    let evidence = scope.requested_acquire_evidence().await?;
    let Some(RequestedAcquireEvidence::Unsent {
        request,
        reservation_id,
        already_assigned,
    }) = evidence.first()
    else {
        return Err(format!("unexpected evidence {evidence:?}").into());
    };
    assert_eq!(request, &seeded.request);
    assert_eq!(*reservation_id, seeded.reservation);
    assert_eq!(*already_assigned, assigned);
    Ok(())
}

pub(super) async fn assert_only_unsent(
    scope: &ConnectionJournal,
    seeded: &Seeded,
    assigned: bool,
) -> TestResult<()> {
    let evidence = scope.requested_acquire_evidence().await?;
    let [
        RequestedAcquireEvidence::Unsent {
            request,
            reservation_id,
            already_assigned,
        },
    ] = evidence.as_slice()
    else {
        return Err(format!("unexpected evidence {evidence:?}").into());
    };
    assert_eq!(request, &seeded.request);
    assert_eq!(*reservation_id, seeded.reservation);
    assert_eq!(*already_assigned, assigned);
    Ok(())
}

pub(super) async fn assert_unknown_then_unsent(
    scope: &ConnectionJournal,
    seeded: &Seeded,
    assigned: bool,
) -> TestResult<()> {
    let evidence = scope.requested_acquire_evidence().await?;
    let [
        RequestedAcquireEvidence::Unknown,
        RequestedAcquireEvidence::Unsent {
            request,
            reservation_id,
            already_assigned,
        },
    ] = evidence.as_slice()
    else {
        return Err(format!("unexpected evidence {evidence:?}").into());
    };
    assert_eq!(request, &seeded.request);
    assert_eq!(*reservation_id, seeded.reservation);
    assert_eq!(*already_assigned, assigned);
    Ok(())
}

pub(super) async fn authorization(world: &World, request_id: i64) -> TestResult<Authorization> {
    authorization_on(world.journal(), request_id).await
}

pub(super) async fn authorization_on(
    journal: &Journal,
    request_id: i64,
) -> TestResult<Authorization> {
    let mut rows = journal.connection().await?.query(
        "SELECT message_id, acquire_state, acquire_response_json, acquire_response_digest, acquire_dispatched FROM connection_request_authorizations WHERE request_id = ?1",
        (request_id,),
    ).await?;
    let row = rows.next().await?.ok_or("authorization")?;
    Ok(Authorization {
        message_id: row.get(0)?,
        state: row.get(1)?,
        json: row.get(2)?,
        digest: row.get(3)?,
        fence: row.get(4)?,
    })
}

pub(super) async fn reservation_state(case: &Case, seeded: &Seeded) -> TestResult<String> {
    reservation_state_on(case.world.journal(), seeded.reservation).await
}

pub(super) async fn reservation_state_on(
    journal: &Journal,
    reservation: i64,
) -> TestResult<String> {
    let mut rows = journal
        .connection()
        .await?
        .query(
            "SELECT state FROM capacity_reservations WHERE id = ?1",
            (reservation,),
        )
        .await?;
    rows.next()
        .await?
        .ok_or("reservation")?
        .get(0)
        .map_err(Into::into)
}

pub(super) async fn reservation_row(journal: &Journal, reservation: i64) -> TestResult<String> {
    let mut rows = journal.connection().await?.query(
        "SELECT state || '/' || remote_cleanup_proven || '/' || local_cleanup_proven || '/' || (SELECT cleanup_proven FROM connection_intents WHERE id = capacity_reservations.intent_id) || '/' || (SELECT COUNT(*) FROM physical_attempt_current WHERE reservation_id = capacity_reservations.id) FROM capacity_reservations WHERE id = ?1",
        (reservation,),
    ).await?;
    rows.next()
        .await?
        .ok_or("reservation row")?
        .get(0)
        .map_err(Into::into)
}

pub(super) async fn column_digest(
    world: &World,
    column: &str,
    request_id: i64,
) -> TestResult<String> {
    let sql = match column {
        "source_digest" => {
            "SELECT source_digest FROM connection_request_authorizations WHERE request_id = ?1"
        }
        "binding_digest" => {
            "SELECT binding_digest FROM connection_request_authorizations WHERE request_id = ?1"
        }
        _ => return Err("unknown authorization column".into()),
    };
    let mut rows = world
        .journal()
        .connection()
        .await?
        .query(sql, (request_id,))
        .await?;
    rows.next()
        .await?
        .ok_or("authorization digest")?
        .get(0)
        .map_err(Into::into)
}

pub(super) async fn flip_column(world: &World, column: &str, request_id: i64) -> TestResult<()> {
    let current = column_digest(world, column, request_id).await?;
    let flipped = flip_digest(&current);
    let changed = world
        .journal()
        .connection()
        .await?
        .execute(
            &format!(
                "UPDATE connection_request_authorizations SET {column} = ?1 WHERE request_id = ?2"
            ),
            (flipped.as_str(), request_id),
        )
        .await?;
    if changed == 1 {
        Ok(())
    } else {
        Err("digest rewind did not update the authorization".into())
    }
}

pub(super) async fn assert_grant(case: &Case, request_id: i64) -> TestResult<()> {
    let row = authorization(&case.world, request_id).await?;
    let (json, digest) = returned(request_id);
    assert_eq!(row.state, "acquired");
    assert_eq!(row.json.as_deref(), Some(json.as_str()));
    assert_eq!(row.digest.as_deref(), Some(digest.as_str()));
    Ok(())
}

pub(super) async fn recovered(seeded: &Seeded, scope: &ConnectionJournal) -> TestResult<()> {
    let candidate = scope
        .acquired_recovery_candidate(
            &seeded.request,
            seeded.reservation,
            seeded.generation,
            &seeded.policy,
        )
        .await?
        .ok_or("acquired recovery did not return the reservation")?;
    assert_eq!(candidate.reservation_id(), seeded.reservation);
    Ok(())
}

pub(super) async fn assert_neighbor(world: &World) -> TestResult<()> {
    let row = authorization(world, NEIGHBOR).await?;
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    assert_eq!(row.fence, None);
    Ok(())
}

pub(super) fn returned(request_id: i64) -> (String, String) {
    let json = format!(r#"{{"kind":"returned","request_ids":[{request_id}]}}"#);
    let digest = digest(json.as_bytes());
    (json, digest)
}

pub(super) fn no_effect() -> (String, String) {
    let json = r#"{"kind":"no_effect"}"#.to_owned();
    let digest = digest(json.as_bytes());
    (json, digest)
}

pub(super) fn uncertain() -> (String, String) {
    let json = r#"{"kind":"uncertain"}"#.to_owned();
    let digest = digest(json.as_bytes());
    (json, digest)
}

fn digest(bytes: &[u8]) -> String {
    crate::digest_hex::lowercase_hex(&Sha256::digest(bytes))
}

fn flip_digest(current: &str) -> String {
    let mut chars = current.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut flipped = String::new();
    flipped.push(if first == '0' { '1' } else { '0' });
    flipped.extend(chars);
    flipped
}
