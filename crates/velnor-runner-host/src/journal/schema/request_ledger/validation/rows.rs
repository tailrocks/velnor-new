// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use sha2::{Digest, Sha256};

use crate::error::HostError;

mod jit;
mod retired_completion;
mod v40;

pub(super) use jit::{validate_jit_rows, validate_legacy_jit_rows};
pub(super) use v40::validate_jit_rows_v40;

pub(super) async fn validate_auth_rows(conn: &turso::Connection) -> Result<(), HostError> {
    let dispatched = authorization_has_dispatched(conn).await?;
    let sql = if dispatched {
        "SELECT connection_id, scale_set_id, request_id, message_id, policy_mode, authority_model, binding_digest, source_digest, source_json, acquire_state, acquire_response_digest, started_message_id, started_event_digest, started_job_id, started_runner_id, started_runner_name, completed_message_id, completed_event_digest, completed_job_id, completed_result, completed_runner_id, completed_runner_name, completed_intent_id, acquire_response_json, (SELECT identity FROM connection_scopes AS s WHERE s.connection_id = connection_request_authorizations.connection_id), acquire_dispatched FROM connection_request_authorizations"
    } else {
        "SELECT connection_id, scale_set_id, request_id, message_id, policy_mode, authority_model, binding_digest, source_digest, source_json, acquire_state, acquire_response_digest, started_message_id, started_event_digest, started_job_id, started_runner_id, started_runner_name, completed_message_id, completed_event_digest, completed_job_id, completed_result, completed_runner_id, completed_runner_name, completed_intent_id, acquire_response_json, (SELECT identity FROM connection_scopes AS s WHERE s.connection_id = connection_request_authorizations.connection_id) FROM connection_request_authorizations"
    };
    let mut rows = conn.query(sql, ()).await.map_err(|_| HostError::Journal)?;
    while let Some(row) = rows.next().await.map_err(|_| HostError::Journal)? {
        validate_auth_row(conn, &row, dispatched).await?;
    }
    Ok(())
}

async fn authorization_has_dispatched(conn: &turso::Connection) -> Result<bool, HostError> {
    let columns =
        super::super::super::read_table_columns(conn, "connection_request_authorizations").await?;
    Ok(columns.contains_key("acquire_dispatched"))
}

struct AuthorizationIdentity {
    connection_id: String,
    scale_set_id: i64,
    request_id: i64,
    binding_digest: String,
    source_json: String,
    acquire_state: String,
    repository_id: i64,
    identity: String,
}

struct AuthorizationEvents {
    intent_id: Option<i64>,
    runner_id: Option<i64>,
    runner_name: Option<String>,
}

async fn validate_auth_row(
    conn: &turso::Connection,
    row: &turso::Row,
    dispatched_present: bool,
) -> Result<(), HostError> {
    let identity = read_authorization_identity(row, dispatched_present)?;
    let events = read_authorization_events(row, &identity.acquire_state)?;
    validate_scope_identity(conn, &identity).await?;
    crate::journal::source_authorization::validate_stored_source(
        &identity.source_json,
        identity.repository_id,
    )?;
    validate_completed_jit(
        conn,
        &identity,
        events.intent_id,
        events.runner_id,
        events.runner_name.as_deref(),
    )
    .await
}

fn read_authorization_identity(
    row: &turso::Row,
    dispatched_present: bool,
) -> Result<AuthorizationIdentity, HostError> {
    let connection_id: String = row.get(0).map_err(|_| HostError::Journal)?;
    let scale_set_id: i64 = row.get(1).map_err(|_| HostError::Journal)?;
    let request_id: i64 = row.get(2).map_err(|_| HostError::Journal)?;
    let message_id: i64 = row.get(3).map_err(|_| HostError::Journal)?;
    let policy_mode: String = row.get(4).map_err(|_| HostError::Journal)?;
    let authority: String = row.get(5).map_err(|_| HostError::Journal)?;
    let binding_digest: String = row.get(6).map_err(|_| HostError::Journal)?;
    let source_digest: String = row.get(7).map_err(|_| HostError::Journal)?;
    let source_json: String = row.get(8).map_err(|_| HostError::Journal)?;
    let acquire_state: String = row.get(9).map_err(|_| HostError::Journal)?;
    let dispatched = if dispatched_present {
        let value: Option<i64> = row.get(25).map_err(|_| HostError::Journal)?;
        Some(value)
    } else {
        None
    };
    let response_digest: Option<String> = row.get(10).map_err(|_| HostError::Journal)?;
    let response_json: Option<String> = row.get(23).map_err(|_| HostError::Journal)?;
    let identity: String = row.get(24).map_err(|_| HostError::Journal)?;
    let identity_json: serde_json::Value =
        serde_json::from_str(&identity).map_err(|_| HostError::Journal)?;
    let repository_id = identity_json
        .get("repository_id")
        .and_then(serde_json::Value::as_i64)
        .filter(|value| *value > 0)
        .ok_or(HostError::Journal)?;
    let valid_response = match (&response_json, &response_digest) {
        (Some(value), Some(expected)) => {
            value.len() <= 4096 && &digest(value.as_bytes()) == expected
        }
        (None, None) => true,
        _ => false,
    };
    let state_is_valid = matches!(
        acquire_state.as_str(),
        "authorized"
            | "requested"
            | "acquired"
            | "no_effect"
            | "already_acquired"
            | "rejected"
            | "uncertain"
    );
    let response_matches_state = if matches!(acquire_state.as_str(), "authorized" | "requested") {
        response_digest.is_none()
    } else {
        response_digest.as_deref().is_some_and(valid_digest)
    };
    if connection_id.is_empty()
        || scale_set_id <= 0
        || request_id <= 0
        || message_id < 0
        || !matches!(policy_mode.as_str(), "repository" | "branch_restricted")
        || authority != "created_empty_exclusive_admin_session_v1"
        || !valid_digest(&binding_digest)
        || !valid_digest(&source_digest)
        || digest(source_json.as_bytes()) != source_digest
        || digest(identity.as_bytes()) != binding_digest
        || !valid_response
        || !state_is_valid
        || !response_matches_state
        || !dispatched_fence_ok(dispatched, &acquire_state)
    {
        return Err(HostError::Journal);
    }
    Ok(AuthorizationIdentity {
        connection_id,
        scale_set_id,
        request_id,
        binding_digest,
        source_json,
        acquire_state,
        repository_id,
        identity,
    })
}

fn dispatched_fence_ok(dispatched: Option<Option<i64>>, state: &str) -> bool {
    let Some(value) = dispatched else {
        return true;
    };
    matches!(value, None | Some(0) | Some(1)) && (state != "authorized" || value.is_none())
}

fn read_authorization_events(
    row: &turso::Row,
    acquire_state: &str,
) -> Result<AuthorizationEvents, HostError> {
    let started_message: Option<i64> = row.get(11).map_err(|_| HostError::Journal)?;
    let started_digest: Option<String> = row.get(12).map_err(|_| HostError::Journal)?;
    let started_job_id: Option<String> = row.get(13).map_err(|_| HostError::Journal)?;
    let started_runner_id: Option<i64> = row.get(14).map_err(|_| HostError::Journal)?;
    let started_runner_name: Option<String> = row.get(15).map_err(|_| HostError::Journal)?;
    let completed_message: Option<i64> = row.get(16).map_err(|_| HostError::Journal)?;
    let completed_digest: Option<String> = row.get(17).map_err(|_| HostError::Journal)?;
    let completed_job_id: Option<String> = row.get(18).map_err(|_| HostError::Journal)?;
    let completed_result: Option<String> = row.get(19).map_err(|_| HostError::Journal)?;
    let completed_runner_id: Option<i64> = row.get(20).map_err(|_| HostError::Journal)?;
    let completed_runner_name: Option<String> = row.get(21).map_err(|_| HostError::Journal)?;
    let completed_intent_id: Option<i64> = row.get(22).map_err(|_| HostError::Journal)?;
    let has_start = started_digest.is_some();
    let has_completion = completed_digest.is_some();
    if !valid_started_event(
        has_start,
        started_message,
        started_digest.as_deref(),
        started_job_id.as_deref(),
        started_runner_id,
        started_runner_name.as_deref(),
    ) || !valid_completed_event(CompletedEventFields {
        present: has_completion,
        message_id: completed_message,
        digest: completed_digest.as_deref(),
        job_id: completed_job_id.as_deref(),
        result: completed_result.as_deref(),
        runner_id: completed_runner_id,
        runner_name: completed_runner_name.as_deref(),
        intent_id: completed_intent_id,
    }) {
        return Err(HostError::Journal);
    }
    let event_state_allowed = matches!(
        acquire_state,
        "acquired" | "already_acquired" | "uncertain" | "requested"
    ) || (acquire_state == "authorized"
        && !has_start
        && has_completion
        && completed_runner_id.is_none());
    if !event_state_allowed && (has_start || has_completion) {
        return Err(HostError::Journal);
    }
    Ok(AuthorizationEvents {
        intent_id: completed_intent_id,
        runner_id: completed_runner_id,
        runner_name: completed_runner_name,
    })
}

fn valid_started_event(
    present: bool,
    message_id: Option<i64>,
    digest_value: Option<&str>,
    job_id: Option<&str>,
    runner_id: Option<i64>,
    runner_name: Option<&str>,
) -> bool {
    present == message_id.is_some()
        && present == runner_id.is_some()
        && present == runner_name.is_some()
        && digest_value.is_none_or(valid_digest)
        && job_id.is_none_or(|value| valid_event_text(value, 256))
        && runner_id.is_none_or(|value| value > 0)
        && runner_name.is_none_or(|value| valid_event_text(value, 128))
}

#[derive(Clone, Copy)]
struct CompletedEventFields<'a> {
    present: bool,
    message_id: Option<i64>,
    digest: Option<&'a str>,
    job_id: Option<&'a str>,
    result: Option<&'a str>,
    runner_id: Option<i64>,
    runner_name: Option<&'a str>,
    intent_id: Option<i64>,
}

fn valid_completed_event(event: CompletedEventFields<'_>) -> bool {
    event.present == event.message_id.is_some()
        && event.digest.is_none_or(valid_digest)
        && event
            .job_id
            .is_none_or(|value| valid_event_text(value, 256))
        && event
            .result
            .is_none_or(|value| valid_event_text(value, 128))
        && event.runner_id.is_some() == event.runner_name.is_some()
        && event.runner_id.is_some() == event.intent_id.is_some()
        && event.runner_id.is_none_or(|value| value > 0)
        && event
            .runner_name
            .is_none_or(|value| valid_event_text(value, 128))
}

async fn validate_scope_identity(
    conn: &turso::Connection,
    authorization: &AuthorizationIdentity,
) -> Result<(), HostError> {
    let mut rows = conn
        .query(
            "SELECT identity FROM connection_scopes WHERE connection_id = ?1",
            [authorization.connection_id.as_str()],
        )
        .await
        .map_err(|_| HostError::Journal)?;
    let stored_identity: String = rows
        .next()
        .await
        .map_err(|_| HostError::Journal)?
        .ok_or(HostError::Journal)?
        .get(0)
        .map_err(|_| HostError::Journal)?;
    if stored_identity == authorization.identity
        && digest(stored_identity.as_bytes()) == authorization.binding_digest
    {
        Ok(())
    } else {
        Err(HostError::Journal)
    }
}

async fn validate_completed_jit(
    conn: &turso::Connection,
    authorization: &AuthorizationIdentity,
    intent_id: Option<i64>,
    runner_id: Option<i64>,
    runner_name: Option<&str>,
) -> Result<(), HostError> {
    let Some(intent_id) = intent_id else {
        return Ok(());
    };
    let mut rows = conn
        .query(
            "SELECT 1 FROM connection_runner_jits WHERE intent_id = ?1 AND connection_id = ?2 AND scale_set_id = ?3 AND completed_request_id = ?4",
            (intent_id, authorization.connection_id.as_str(), authorization.scale_set_id, authorization.request_id),
        )
        .await
        .map_err(|_| HostError::Journal)?;
    if rows.next().await.map_err(|_| HostError::Journal)?.is_some() {
        return Ok(());
    }
    retired_completion::validate(conn, authorization, intent_id, runner_id, runner_name).await
}

fn digest(value: &[u8]) -> String {
    let mut output = String::with_capacity(64);
    for byte in Sha256::digest(value) {
        use std::fmt::Write as _;
        let _written = write!(output, "{byte:02x}");
    }
    output
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn valid_event_text(value: &str, maximum: usize) -> bool {
    value.len() <= maximum && !value.chars().any(char::is_control)
}
