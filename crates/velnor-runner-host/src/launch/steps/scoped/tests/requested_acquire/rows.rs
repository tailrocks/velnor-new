// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use sha2::{Digest, Sha256};

use crate::journal::{ConnectionJournal, Journal, RequestedAcquireEvidence};

use super::super::TestResult;
use super::super::world::{REQUEST_ID, World};
use super::{Authorization, NEIGHBOR, Prepared};

pub(super) async fn rewind(prepared: &Prepared, fence: i64) -> TestResult<()> {
    let changed = prepared
        .world
        .journal()
        .connection()
        .await?
        .execute(
            "UPDATE connection_request_authorizations SET acquire_state = 'requested', acquire_response_json = NULL, acquire_response_digest = NULL, acquire_dispatched = ?1 WHERE request_id = ?2",
            (fence, REQUEST_ID),
        )
        .await?;
    if changed == 1 {
        Ok(())
    } else {
        Err("authorization rewind did not update the acquired row".into())
    }
}

pub(super) async fn insert_neighbor(world: &World) -> TestResult<()> {
    let changed = world.journal().connection().await?.execute(
        "INSERT INTO connection_request_authorizations (connection_id, scale_set_id, request_id, message_id, policy_mode, authority_model, binding_digest, source_digest, source_json, acquire_state, acquire_response_json, acquire_response_digest, acquire_dispatched) SELECT connection_id, scale_set_id, ?1, message_id, policy_mode, authority_model, binding_digest, source_digest, source_json, 'requested', NULL, NULL, NULL FROM connection_request_authorizations WHERE request_id = ?2",
        (NEIGHBOR, REQUEST_ID),
    ).await?;
    if changed == 1 {
        Ok(())
    } else {
        Err("neighbor authorization was not inserted".into())
    }
}

pub(super) async fn mark_storage_initialization(prepared: &Prepared) -> TestResult<()> {
    let connection = prepared.world.journal().connection().await?;
    for role in ["runner-home", "runner-work"] {
        let claimed = connection.execute(
            "UPDATE capacity_reservation_provisioning_objects SET create_state = 'requested' WHERE reservation_id = ?1 AND role = ?2 AND create_state = 'unclaimed' AND docker_id IS NULL",
            (prepared.reservation, role),
        ).await?;
        let created = connection.execute(
            "UPDATE capacity_reservation_provisioning_objects SET create_state = 'created', docker_id = docker_name WHERE reservation_id = ?1 AND role = ?2 AND create_state = 'requested' AND docker_id IS NULL",
            (prepared.reservation, role),
        ).await?;
        if claimed != 1 || created != 1 {
            return Err(format!("volume {role} could not be marked created").into());
        }
    }
    let image = format!("sha256:{}", "1".repeat(64));
    let source = "2".repeat(40);
    let inserted = connection.execute(
        "INSERT INTO capacity_reservation_storage_initialization (reservation_id, connection_id, operation_id, generation, engine_id, docker_root_digest, image_runtime_id, image_source_sha, nano_cpus, memory_bytes, pids_limit, home_volume, work_volume, helper_name, create_state, start_state, result_state, remove_state, operation_key) SELECT r.id, r.connection_id, r.intent_id, 1, r.engine_id, r.docker_root_digest, ?1, ?2, 500000000, 67108864, 16, home.docker_name, work.docker_name, 'velnor-init-' || CAST(r.intent_id AS TEXT) || '-1', 'requested', 'not_requested', 'not_requested', 'not_requested', CAST(r.intent_id AS TEXT) || '-1' FROM capacity_reservations AS r JOIN capacity_reservation_provisioning_objects AS home ON home.reservation_id = r.id AND home.role = 'runner-home' JOIN capacity_reservation_provisioning_objects AS work ON work.reservation_id = r.id AND work.role = 'runner-work' WHERE r.id = ?3",
        (image.as_str(), source.as_str(), prepared.reservation),
    ).await?;
    if inserted == 1 {
        Ok(())
    } else {
        Err("storage initialization row was not inserted".into())
    }
}

pub(super) async fn assert_unsent(
    scope: &ConnectionJournal,
    reservation: i64,
    assigned: bool,
) -> TestResult<()> {
    let evidence = scope.requested_acquire_evidence().await?;
    let [first] = evidence.as_slice() else {
        return Err(format!("evidence length {}", evidence.len()).into());
    };
    let RequestedAcquireEvidence::Unsent {
        request,
        reservation_id,
        already_assigned,
    } = first
    else {
        return Err("primary row is not an unsent acquire".into());
    };
    assert_eq!(request.request_id(), Some(REQUEST_ID));
    assert_eq!(*reservation_id, reservation);
    assert_eq!(*already_assigned, assigned);
    Ok(())
}

pub(super) async fn assert_unanswered(prepared: &Prepared) -> TestResult<()> {
    let row = authorization(&prepared.world, REQUEST_ID).await?;
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    assert_eq!(row.fence, Some(1));
    Ok(())
}

pub(super) async fn assert_grant(prepared: &Prepared) -> TestResult<()> {
    let row = authorization(&prepared.world, REQUEST_ID).await?;
    let (json, digest) = returned(REQUEST_ID);
    assert_eq!(row.state, "acquired");
    assert_eq!(row.json.as_deref(), Some(json.as_str()));
    assert_eq!(row.digest.as_deref(), Some(digest.as_str()));
    Ok(())
}

pub(super) async fn recovered(prepared: &Prepared) -> TestResult<()> {
    let candidate = prepared
        .world
        .scope()
        .acquired_recovery_candidate(
            &prepared.request,
            prepared.reservation,
            prepared.generation,
            &prepared.policy,
        )
        .await?
        .ok_or("acquired recovery did not return the reservation")?;
    assert_eq!(candidate.reservation_id(), prepared.reservation);
    Ok(())
}

pub(super) async fn assert_neighbor(world: &World) -> TestResult<()> {
    let row = authorization(world, NEIGHBOR).await?;
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    assert_eq!(row.fence, None);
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
        "SELECT acquire_state, acquire_response_json, acquire_response_digest, acquire_dispatched FROM connection_request_authorizations WHERE request_id = ?1",
        (request_id,),
    ).await?;
    let row = rows.next().await?.ok_or("authorization")?;
    Ok(Authorization {
        state: row.get(0)?,
        json: row.get(1)?,
        digest: row.get(2)?,
        fence: row.get(3)?,
    })
}

pub(super) async fn reservation_state(prepared: &Prepared) -> TestResult<String> {
    reservation_state_on(prepared.world.journal(), prepared.reservation).await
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

pub(super) async fn reservation_for(journal: &Journal) -> TestResult<i64> {
    let mut rows = journal
        .connection()
        .await?
        .query(
            "SELECT reservation_id FROM connection_request_reservations WHERE request_id = ?1",
            (REQUEST_ID,),
        )
        .await?;
    rows.next()
        .await?
        .ok_or("reservation link")?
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

pub(super) async fn column_digest(world: &World, column: &str) -> TestResult<String> {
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
        .query(sql, (REQUEST_ID,))
        .await?;
    rows.next()
        .await?
        .ok_or("authorization digest")?
        .get(0)
        .map_err(Into::into)
}

fn returned(request_id: i64) -> (String, String) {
    let json = format!(r#"{{"kind":"returned","request_ids":[{request_id}]}}"#);
    let digest = digest(json.as_bytes());
    (json, digest)
}

pub(super) fn no_effect() -> (String, String) {
    let json = r#"{"kind":"no_effect"}"#.to_owned();
    let digest = digest(json.as_bytes());
    (json, digest)
}

fn digest(bytes: &[u8]) -> String {
    crate::digest_hex::lowercase_hex(&Sha256::digest(bytes))
}

pub(super) fn flip_digest(current: &str) -> String {
    let mut chars = current.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut flipped = String::new();
    flipped.push(if first == '0' { '1' } else { '0' });
    flipped.extend(chars);
    flipped
}
