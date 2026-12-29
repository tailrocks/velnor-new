// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod validation;

use crate::error::HostError;

pub(super) async fn bootstrap(conn: &turso::Connection) -> Result<(), HostError> {
    for statement in [
        "CREATE TABLE IF NOT EXISTS connection_request_authorizations (connection_id TEXT NOT NULL REFERENCES connection_scopes(connection_id), scale_set_id INTEGER NOT NULL CHECK (scale_set_id > 0), request_id INTEGER NOT NULL CHECK (request_id > 0), message_id INTEGER NOT NULL CHECK (message_id >= 0), policy_mode TEXT NOT NULL CHECK (policy_mode IN ('repository', 'branch_restricted')), authority_model TEXT NOT NULL CHECK (authority_model = 'created_empty_exclusive_admin_session_v1'), binding_digest TEXT NOT NULL CHECK (length(binding_digest) = 64 AND binding_digest NOT GLOB '*[^0-9a-f]*'), source_digest TEXT NOT NULL CHECK (length(source_digest) = 64 AND source_digest NOT GLOB '*[^0-9a-f]*'), source_json TEXT NOT NULL CHECK (length(CAST(source_json AS BLOB)) BETWEEN 1 AND 32768), acquire_state TEXT NOT NULL CHECK (acquire_state IN ('authorized', 'requested', 'acquired', 'no_effect', 'already_acquired', 'rejected', 'uncertain')), acquire_response_json TEXT CHECK (acquire_response_json IS NULL OR length(CAST(acquire_response_json AS BLOB)) <= 4096), acquire_response_digest TEXT CHECK (acquire_response_digest IS NULL OR (length(acquire_response_digest) = 64 AND acquire_response_digest NOT GLOB '*[^0-9a-f]*')), started_message_id INTEGER CHECK (started_message_id IS NULL OR started_message_id >= 0), started_event_digest TEXT CHECK (started_event_digest IS NULL OR (length(started_event_digest) = 64 AND started_event_digest NOT GLOB '*[^0-9a-f]*')), started_job_id TEXT CHECK (started_job_id IS NULL OR length(CAST(started_job_id AS BLOB)) <= 256), started_runner_id INTEGER CHECK (started_runner_id IS NULL OR started_runner_id > 0), started_runner_name TEXT CHECK (started_runner_name IS NULL OR length(CAST(started_runner_name AS BLOB)) BETWEEN 1 AND 128), completed_message_id INTEGER CHECK (completed_message_id IS NULL OR completed_message_id >= 0), completed_event_digest TEXT CHECK (completed_event_digest IS NULL OR (length(completed_event_digest) = 64 AND completed_event_digest NOT GLOB '*[^0-9a-f]*')), completed_job_id TEXT CHECK (completed_job_id IS NULL OR length(CAST(completed_job_id AS BLOB)) <= 256), completed_result TEXT CHECK (completed_result IS NULL OR length(CAST(completed_result AS BLOB)) <= 128), completed_runner_id INTEGER CHECK (completed_runner_id IS NULL OR completed_runner_id > 0), completed_runner_name TEXT CHECK (completed_runner_name IS NULL OR length(CAST(completed_runner_name AS BLOB)) BETWEEN 1 AND 128), completed_intent_id INTEGER REFERENCES connection_intents(id), PRIMARY KEY (connection_id, scale_set_id, request_id), CHECK ((acquire_state IN ('authorized', 'requested') AND acquire_response_json IS NULL AND acquire_response_digest IS NULL) OR (acquire_state NOT IN ('authorized', 'requested') AND acquire_response_json IS NOT NULL AND acquire_response_digest IS NOT NULL)), CHECK ((started_event_digest IS NULL AND started_message_id IS NULL AND started_job_id IS NULL AND started_runner_id IS NULL AND started_runner_name IS NULL) OR (started_event_digest IS NOT NULL AND started_message_id IS NOT NULL AND started_runner_id IS NOT NULL AND started_runner_name IS NOT NULL)), CHECK ((completed_event_digest IS NULL AND completed_message_id IS NULL AND completed_job_id IS NULL AND completed_result IS NULL AND completed_runner_id IS NULL AND completed_runner_name IS NULL AND completed_intent_id IS NULL) OR (completed_event_digest IS NOT NULL AND completed_message_id IS NOT NULL AND ((completed_runner_id IS NULL AND completed_runner_name IS NULL AND completed_intent_id IS NULL) OR (completed_runner_id IS NOT NULL AND completed_runner_name IS NOT NULL AND completed_intent_id IS NOT NULL)))))",
        "CREATE INDEX IF NOT EXISTS connection_request_authorization_state ON connection_request_authorizations(connection_id, scale_set_id, acquire_state, request_id)",
        "CREATE INDEX IF NOT EXISTS connection_request_completion_intent ON connection_request_authorizations(connection_id, scale_set_id, completed_intent_id) WHERE completed_intent_id IS NOT NULL",
        "CREATE TABLE IF NOT EXISTS connection_runner_jits (intent_id INTEGER PRIMARY KEY REFERENCES connection_intents(id), connection_id TEXT NOT NULL REFERENCES connection_scopes(connection_id), scale_set_id INTEGER NOT NULL CHECK (scale_set_id > 0), witness_request_id INTEGER NOT NULL CHECK (witness_request_id > 0), requested_name TEXT NOT NULL CHECK (length(CAST(requested_name AS BLOB)) BETWEEN 1 AND 128), state TEXT NOT NULL CHECK (state IN ('claimed', 'uncertain', 'bound', 'start_requested', 'start_uncertain', 'ready', 'started', 'completed', 'cleaned')), runner_id INTEGER CHECK (runner_id IS NULL OR runner_id > 0), runner_name TEXT CHECK (runner_name IS NULL OR length(CAST(runner_name AS BLOB)) BETWEEN 1 AND 128), started_request_id INTEGER CHECK (started_request_id IS NULL OR started_request_id > 0), completed_request_id INTEGER CHECK (completed_request_id IS NULL OR completed_request_id > 0), FOREIGN KEY (connection_id, scale_set_id, witness_request_id) REFERENCES connection_request_authorizations(connection_id, scale_set_id, request_id), FOREIGN KEY (connection_id, scale_set_id, started_request_id) REFERENCES connection_request_authorizations(connection_id, scale_set_id, request_id), FOREIGN KEY (connection_id, scale_set_id, completed_request_id) REFERENCES connection_request_authorizations(connection_id, scale_set_id, request_id), CHECK ((state IN ('claimed', 'uncertain') AND runner_id IS NULL AND runner_name IS NULL) OR (state NOT IN ('claimed', 'uncertain') AND runner_id IS NOT NULL AND runner_name IS NOT NULL)), CHECK (state != 'started' OR started_request_id IS NOT NULL), CHECK (state != 'completed' OR completed_request_id IS NOT NULL))",
        "CREATE UNIQUE INDEX IF NOT EXISTS connection_runner_jit_id ON connection_runner_jits(connection_id, scale_set_id, runner_id) WHERE runner_id IS NOT NULL",
        "CREATE UNIQUE INDEX IF NOT EXISTS connection_runner_jit_name ON connection_runner_jits(connection_id, scale_set_id, runner_name) WHERE runner_name IS NOT NULL AND state != 'cleaned'",
        "CREATE UNIQUE INDEX IF NOT EXISTS connection_runner_jit_witness ON connection_runner_jits(connection_id, scale_set_id, witness_request_id) WHERE state != 'cleaned'",
        "CREATE UNIQUE INDEX IF NOT EXISTS connection_runner_jit_started_request ON connection_runner_jits(connection_id, scale_set_id, started_request_id) WHERE started_request_id IS NOT NULL",
        "CREATE UNIQUE INDEX IF NOT EXISTS connection_runner_jit_completed_request ON connection_runner_jits(connection_id, scale_set_id, completed_request_id) WHERE completed_request_id IS NOT NULL",
    ] {
        conn.execute(statement, ())
            .await
            .map_err(|_| HostError::Journal)?;
    }
    validation::validate_bootstrap(conn).await
}

pub(super) async fn upgrade_cleaned_runner_state(
    conn: &turso::Connection,
) -> Result<(), HostError> {
    validation::validate_v10(conn).await?;
    let old_sql = jit_table_sql(conn).await?;
    let old_table = "CREATE TABLE connection_runner_jits (";
    let old_check =
        "CHECK (state NOT IN ('completed', 'cleaned') OR completed_request_id IS NOT NULL)";
    if old_sql.matches(old_table).count() != 1 || old_sql.matches(old_check).count() != 1 {
        return Err(HostError::Journal);
    }
    let new_sql = old_sql
        .replacen(old_table, "CREATE TABLE connection_runner_jits_v11 (", 1)
        .replacen(
            old_check,
            "CHECK (state != 'completed' OR completed_request_id IS NOT NULL)",
            1,
        );
    conn.execute(&new_sql, ())
        .await
        .map_err(|_| HostError::Journal)?;
    conn.execute(
        "INSERT INTO connection_runner_jits_v11 (intent_id, connection_id, scale_set_id, witness_request_id, requested_name, state, runner_id, runner_name, started_request_id, completed_request_id) SELECT j.intent_id, j.connection_id, j.scale_set_id, j.witness_request_id, j.requested_name, CASE WHEN j.state IN ('bound', 'start_requested', 'start_uncertain', 'ready', 'started') AND j.runner_id IS NOT NULL AND j.runner_name IS NOT NULL AND EXISTS (SELECT 1 FROM connection_intents AS i WHERE i.id = j.intent_id AND i.connection_id = j.connection_id AND i.cleanup_proven = 1) AND EXISTS (SELECT 1 FROM capacity_reservations AS r WHERE r.intent_id = j.intent_id AND r.connection_id = j.connection_id AND r.state = 'released' AND r.remote_cleanup_proven = 1 AND r.local_cleanup_proven = 1) THEN 'cleaned' ELSE j.state END, j.runner_id, j.runner_name, j.started_request_id, j.completed_request_id FROM connection_runner_jits AS j",
        (),
    )
    .await
    .map_err(|_| HostError::Journal)?;
    conn.execute("DROP TABLE connection_runner_jits", ())
        .await
        .map_err(|_| HostError::Journal)?;
    conn.execute(
        "ALTER TABLE connection_runner_jits_v11 RENAME TO connection_runner_jits",
        (),
    )
    .await
    .map_err(|_| HostError::Journal)?;
    for index in [
        "CREATE UNIQUE INDEX connection_runner_jit_id ON connection_runner_jits(connection_id, scale_set_id, runner_id) WHERE runner_id IS NOT NULL",
        "CREATE UNIQUE INDEX connection_runner_jit_name ON connection_runner_jits(connection_id, scale_set_id, runner_name) WHERE runner_name IS NOT NULL AND state != 'cleaned'",
        "CREATE UNIQUE INDEX connection_runner_jit_witness ON connection_runner_jits(connection_id, scale_set_id, witness_request_id) WHERE state != 'cleaned'",
        "CREATE UNIQUE INDEX connection_runner_jit_started_request ON connection_runner_jits(connection_id, scale_set_id, started_request_id) WHERE started_request_id IS NOT NULL",
        "CREATE UNIQUE INDEX connection_runner_jit_completed_request ON connection_runner_jits(connection_id, scale_set_id, completed_request_id) WHERE completed_request_id IS NOT NULL",
    ] {
        conn.execute(index, ())
            .await
            .map_err(|_| HostError::Journal)?;
    }
    validation::validate_bootstrap(conn).await
}

async fn jit_table_sql(conn: &turso::Connection) -> Result<String, HostError> {
    let mut rows = conn
        .query(
            "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = 'connection_runner_jits'",
            (),
        )
        .await
        .map_err(|_| HostError::Journal)?;
    rows.next()
        .await
        .map_err(|_| HostError::Journal)?
        .ok_or(HostError::Journal)?
        .get(0)
        .map_err(|_| HostError::Journal)
}

pub(super) async fn validate(conn: &turso::Connection) -> Result<(), HostError> {
    validation::validate(conn).await
}

pub(super) async fn validate_v40(conn: &turso::Connection) -> Result<(), HostError> {
    validation::validate_v40(conn).await
}

pub(super) async fn migrate_v62_to_v63(conn: &turso::Connection) -> Result<(), HostError> {
    super::validate_persisted_schema(conn).await?;
    let mut sql = authorization_table_sql(conn).await?;
    let had_dispatched = sql.contains("acquire_dispatched");
    if !had_dispatched {
        let marker = if sql.contains("connection_intents (id), PRIMARY KEY") {
            "connection_intents (id), PRIMARY KEY"
        } else {
            "connection_intents(id), PRIMARY KEY"
        };
        let column = sql.replacen(
            marker,
            "connection_intents (id), acquire_dispatched INTEGER CHECK (acquire_dispatched IS NULL OR acquire_dispatched IN (0, 1)), PRIMARY KEY",
            1,
        );
        let checked = column.replacen(
            "completed_intent_id IS NOT NULL)))))",
            "completed_intent_id IS NOT NULL)))), CHECK (acquire_state != 'authorized' OR acquire_dispatched IS NULL))",
            1,
        );
        if column == sql || checked == column || !checked.contains("acquire_dispatched") {
            return Err(HostError::Journal);
        }
        sql = checked;
    }
    let create = sql.replacen(
        "connection_request_authorizations",
        "connection_request_authorizations_v63",
        1,
    );
    if create == sql || !create.contains("acquire_dispatched") {
        return Err(HostError::Journal);
    }
    execute(conn, create.as_str()).await?;
    let dispatched = if had_dispatched {
        "acquire_dispatched"
    } else {
        "NULL"
    };
    execute(
        conn,
        &format!(
            "INSERT INTO connection_request_authorizations_v63 (connection_id, scale_set_id, request_id, message_id, policy_mode, authority_model, binding_digest, source_digest, source_json, acquire_state, acquire_response_json, acquire_response_digest, started_message_id, started_event_digest, started_job_id, started_runner_id, started_runner_name, completed_message_id, completed_event_digest, completed_job_id, completed_result, completed_runner_id, completed_runner_name, completed_intent_id, acquire_dispatched) SELECT connection_id, scale_set_id, request_id, message_id, policy_mode, authority_model, binding_digest, source_digest, source_json, acquire_state, acquire_response_json, acquire_response_digest, started_message_id, started_event_digest, started_job_id, started_runner_id, started_runner_name, completed_message_id, completed_event_digest, completed_job_id, completed_result, completed_runner_id, completed_runner_name, completed_intent_id, {dispatched} FROM connection_request_authorizations",
        ),
    )
    .await?;
    let references = suspend_schema_objects(conn).await?;
    execute(conn, "DROP TABLE connection_request_authorizations").await?;
    execute(
        conn,
        "ALTER TABLE connection_request_authorizations_v63 RENAME TO connection_request_authorizations",
    )
    .await?;
    for index in [
        "CREATE INDEX connection_request_authorization_state ON connection_request_authorizations(connection_id, scale_set_id, acquire_state, request_id)",
        "CREATE INDEX connection_request_completion_intent ON connection_request_authorizations(connection_id, scale_set_id, completed_intent_id) WHERE completed_intent_id IS NOT NULL",
    ] {
        execute(conn, index).await?;
    }
    for sql in references {
        execute(conn, &sql).await?;
    }
    execute(conn, "PRAGMA user_version = 63").await?;
    Ok(())
}

const AUTH_DEPENDENT_SCHEMA_OBJECTS: &[(&str, &str)] = &[
    ("trigger", "connection_request_reservations_insert_guard"),
    ("trigger", "execution_proof_approval_auth_guard"),
    ("trigger", "execution_proof_insert_witness_guard"),
    (
        "trigger",
        "jit_conflict_metadata_claim_proof_guard_recovery_core",
    ),
    (
        "trigger",
        "jit_conflict_metadata_claim_proof_guard_recovery_detail",
    ),
    (
        "trigger",
        "jit_conflict_metadata_claim_proof_guard_remote_history",
    ),
    (
        "trigger",
        "jit_conflict_metadata_claim_proof_guard_remote_no_events",
    ),
    ("trigger", "local_worker_exit_insert_guard"),
    ("trigger", "physical_attempt_current_insert_guard"),
    ("trigger", "physical_attempt_insert_guard"),
    (
        "trigger",
        "physical_attempt_jit_conflict_claim_insert_guard",
    ),
    (
        "trigger",
        "physical_attempt_jit_conflict_progress_insert_guard",
    ),
    (
        "trigger",
        "physical_attempt_jit_conflict_receipt_insert_guard",
    ),
    (
        "trigger",
        "physical_attempt_jit_conflict_settlement_insert_guard",
    ),
    (
        "trigger",
        "physical_attempt_jit_interrupted_claim_insert_guard",
    ),
    ("trigger", "physical_attempt_outcome_insert_guard"),
    (
        "trigger",
        "physical_attempt_post_jit_retirement_claim_insert_guard",
    ),
    ("trigger", "reservation_network_transition"),
    ("trigger", "unbound_current_identity_claim_guard"),
    ("trigger", "unbound_current_identity_progress_guard"),
    ("trigger", "unbound_current_identity_retirement_guard"),
    ("trigger", "unbound_current_identity_target_guard"),
    ("trigger", "unbound_initializer_abort_owner_guard"),
    ("view", "capacity_reservation_unbound_classifications"),
    ("view", "capacity_reservation_unbound_owners"),
];

async fn suspend_schema_objects(conn: &turso::Connection) -> Result<Vec<String>, HostError> {
    let mut rows = conn
        .query(
            "SELECT rowid, type, name, sql FROM sqlite_schema WHERE sql IS NOT NULL AND type IN ('trigger', 'view') ORDER BY rowid",
            (),
        )
        .await
        .map_err(|_| HostError::Journal)?;
    let mut all = Vec::new();
    while let Some(row) = rows.next().await.map_err(|_| HostError::Journal)? {
        all.push((
            row.get::<i64>(0).map_err(|_| HostError::Journal)?,
            row.get::<String>(1).map_err(|_| HostError::Journal)?,
            row.get::<String>(2).map_err(|_| HostError::Journal)?,
            row.get::<String>(3).map_err(|_| HostError::Journal)?,
        ));
    }
    drop(rows);
    let mut selected = vec![false; all.len()];
    for (index, (_, _, _, sql)) in all.iter().enumerate() {
        if sql
            .to_ascii_lowercase()
            .contains("connection_request_authorizations")
        {
            selected[index] = true;
        }
    }
    loop {
        let names: Vec<String> = all
            .iter()
            .zip(&selected)
            .filter(|(_, chosen)| **chosen)
            .map(|((_, _, name, _), _)| name.to_ascii_lowercase())
            .collect();
        let mut changed = false;
        for (index, (_, _, _, sql)) in all.iter().enumerate() {
            if selected[index] {
                continue;
            }
            let lowered = sql.to_ascii_lowercase();
            if names.iter().any(|name| lowered.contains(name)) {
                selected[index] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut found: Vec<(&str, &str)> = all
        .iter()
        .zip(&selected)
        .filter(|(_, chosen)| **chosen)
        .map(|((_, kind, name, _), _)| (kind.as_str(), name.as_str()))
        .collect();
    found.sort_unstable();
    let mut expected = AUTH_DEPENDENT_SCHEMA_OBJECTS.to_vec();
    expected.sort_unstable();
    if found != expected {
        return Err(HostError::Journal);
    }
    for (_, kind, name, _) in all.iter().rev() {
        let verb = match kind.as_str() {
            "trigger" => "TRIGGER",
            "view" => "VIEW",
            _ => return Err(HostError::Journal),
        };
        execute(
            conn,
            &format!("DROP {verb} \"{}\"", name.replace('"', "\"\"")),
        )
        .await?;
    }
    Ok(all.into_iter().map(|(_, _, _, sql)| sql).collect())
}

async fn execute(conn: &turso::Connection, sql: &str) -> Result<(), HostError> {
    conn.execute(sql, ())
        .await
        .map_err(|_| HostError::Journal)?;
    Ok(())
}

async fn authorization_table_sql(conn: &turso::Connection) -> Result<String, HostError> {
    let mut rows = conn
        .query(
            "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = 'connection_request_authorizations'",
            (),
        )
        .await
        .map_err(|_| HostError::Journal)?;
    rows.next()
        .await
        .map_err(|_| HostError::Journal)?
        .ok_or(HostError::Journal)?
        .get(0)
        .map_err(|_| HostError::Journal)
}
