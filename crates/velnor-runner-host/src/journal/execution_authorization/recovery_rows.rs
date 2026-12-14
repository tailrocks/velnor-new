// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use sha2::{Digest, Sha256};

pub(super) const INODE: i64 = 11;

const CONNECTION: &str = "conn-test-1";
const SCALE_SET: i64 = 7;
const HEX: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const ROOT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const RUNNER: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const DIND: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
const PROJECTION: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const CONTEXT: &str = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
const SOURCE: &str = "1111111111111111111111111111111111111111";
const IMAGE: &str = "sha256:2222222222222222222222222222222222222222222222222222222222222222";
const BOOT: &str = "01234567-89ab-cdef-0123-456789abcdef";
const JSON: &str = r#"{"allow":true}"#;
const RECOVERY_JSON: &str = "{}";

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

pub(super) struct Decision {
    pub(super) intent_id: i64,
    pub(super) state: &'static str,
    pub(super) phase: Option<&'static str>,
}

pub(super) async fn seed(connection: &turso::Connection, rows: &[Decision]) -> TestResult {
    let saved = triggers(connection).await?;
    for (name, _) in &saved {
        exec(connection, &format!("DROP TRIGGER {name}")).await?;
    }
    let inserted = insert_rows(connection, rows).await;
    for (_, sql) in &saved {
        exec(connection, sql).await?;
    }
    inserted
}

async fn insert_rows(connection: &turso::Connection, rows: &[Decision]) -> TestResult {
    exec(
        connection,
        &format!("INSERT INTO connection_scopes (connection_id, identity) VALUES ('{CONNECTION}', '{CONNECTION}')"),
    )
    .await?;
    exec(
        connection,
        &format!(
            "INSERT INTO connection_job_authority_policies (connection_id, generation, binding_digest, policy_digest, policy_json) VALUES ('{CONNECTION}', 1, '{HEX}', '{HEX}', '{{}}')"
        ),
    )
    .await?;
    for row in rows {
        insert_decision(connection, row).await?;
    }
    Ok(())
}

async fn insert_decision(connection: &turso::Connection, row: &Decision) -> TestResult {
    let id = row.intent_id;
    let challenge = format!("{id:064x}");
    let digest = format!("{:064x}", id + 32);
    exec(
        connection,
        &format!(
            "INSERT INTO connection_intents (id, connection_id, kind, subject, state, scale_set_id) VALUES ({id}, '{CONNECTION}', 'launch', 'req-{id}', 'pending', {SCALE_SET})"
        ),
    )
    .await?;
    exec(
        connection,
        &format!(
            "INSERT INTO capacity_reservations (id, intent_id, connection_id, assignment_key, engine_id, docker_root_digest, binding_digest, cpu_millicores, memory_bytes, state) VALUES ({id}, {id}, '{CONNECTION}', 'assign-{id}', 'engine-1', '{ROOT}', '{HEX}', 1000, 1073741824, 'reserved')"
        ),
    )
    .await?;
    exec(
        connection,
        &format!(
            "INSERT INTO connection_request_authorizations (connection_id, scale_set_id, request_id, message_id, policy_mode, authority_model, binding_digest, source_digest, source_json, acquire_state, acquire_response_json, acquire_response_digest) VALUES ('{CONNECTION}', {SCALE_SET}, {id}, {id}, 'repository', 'created_empty_exclusive_admin_session_v1', '{HEX}', '{HEX}', '{{}}', 'acquired', '{{}}', '{HEX}')"
        ),
    )
    .await?;
    exec(
        connection,
        &format!(
            "INSERT INTO connection_execution_proofs (intent_id, reservation_id, connection_id, scale_set_id, witness_request_id, binding_digest, generation, policy_digest, engine_id, docker_root_digest, runner_id, runner_name, runner_container_id, dind_container_id, instance_binding_digest, challenge, channel_digest, channel_json, challenge_state, challenge_json, challenge_digest, proof_state, actual_request_id, deny_code) VALUES ({id}, {id}, '{CONNECTION}', {SCALE_SET}, {id}, '{HEX}', 1, '{HEX}', 'engine-1', '{ROOT}', 21, 'runner', '{RUNNER}', '{DIND}', '{HEX}', '{challenge}', '{HEX}', '{{}}', 'abandoned', '{{}}', '{HEX}', 'denied', {id}, 'interrupted_after_restart')"
        ),
    )
    .await?;
    let receipt = if row.state == "delivered" {
        format!(
            ", decision_file_path, decision_file_inode, decision_file_bytes, decision_file_uid, decision_file_gid, decision_file_mode, decision_mount_id, decision_device_major, decision_device_minor, decision_statx_device_major, decision_statx_device_minor, decision_fs_type_magic, decision_filesystem_id, decision_filesystem_instance_digest, decision_read_only, decision_no_copy) VALUES ({id}, {id}, '{CONNECTION}', {SCALE_SET}, {id}, {id}, '{challenge}', 1, '{HEX}', '{HEX}', 1, '{digest}', '{JSON}', 'delivered', '/opt/velnor/source-proof/control/decision.json', {INODE}, 14, 0, 0, 292, 1, 0, 0, 0, 0, '9123683e00000000', '0000000000000001', '{HEX}', 1, 1)"
        )
    } else {
        format!(
            ") VALUES ({id}, {id}, '{CONNECTION}', {SCALE_SET}, {id}, {id}, '{challenge}', 1, '{HEX}', '{HEX}', 1, '{digest}', '{JSON}', '{}')",
            row.state
        )
    };
    exec(
        connection,
        &format!(
            "INSERT INTO connection_execution_decisions (intent_id, reservation_id, connection_id, scale_set_id, witness_request_id, actual_request_id, challenge, generation, policy_digest, request_digest, allow, decision_digest, decision_json, delivery_state{receipt}"
        ),
    )
    .await?;
    if let Some(phase) = row.phase {
        insert_publication(connection, id, &digest, phase).await?;
    }
    Ok(())
}

async fn insert_publication(
    connection: &turso::Connection,
    id: i64,
    digest: &str,
    phase: &str,
) -> TestResult {
    let operation = format!("{id:032x}");
    let name = format!("velnor-execution-publication-{operation}");
    let recovery = sha256(RECOVERY_JSON);
    exec(
        connection,
        &format!(
            "INSERT INTO resource_probe_operations (operation_id, instance_id, engine_id, docker_root_digest, source_revision, runtime_image_id, image_binding_digest, operation_name, role, projection_digest, phase, helper_role, probe_purpose) VALUES ('{operation}', '{operation}', 'engine-1', '{ROOT}', '{SOURCE}', '{IMAGE}', '{HEX}', '{name}', 'resource-probe', '{PROJECTION}', '{phase}', 'execution-publication', 'none')"
        ),
    )
    .await?;
    exec(
        connection,
        &format!(
            "INSERT INTO execution_publication_operations (operation_id, parent_kind, parent_operation_id, reservation_id, connection_id, scale_set_id, witness_request_id, actual_request_id, runner_id, runner_name, runner_container_id, dind_container_id, engine_id, docker_root_digest, metadata_volume_name, metadata_volume_id, metadata_layout_version, metadata_layout_digest, guest_boot_id, payload_sha256, claim_digest, projection_digest, context_digest, recovery_projection_json, recovery_projection_sha256) VALUES ('{operation}', 'decision', {id}, {id}, '{CONNECTION}', {SCALE_SET}, {id}, {id}, 21, 'runner', '{RUNNER}', '{DIND}', 'engine-1', '{ROOT}', 'metadata', 'metadata', 2, '{HEX}', '{BOOT}', '{digest}', '{digest}', '{PROJECTION}', '{CONTEXT}', '{RECOVERY_JSON}', '{recovery}')"
        ),
    )
    .await
}

fn sha256(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut encoded = String::with_capacity(digest.len() * 2);
    for byte in digest {
        encoded.push(char::from(b"0123456789abcdef"[usize::from(byte >> 4)]));
        encoded.push(char::from(b"0123456789abcdef"[usize::from(byte & 0x0f)]));
    }
    encoded
}

async fn triggers(connection: &turso::Connection) -> TestResult<Vec<(String, String)>> {
    let mut rows = connection
        .query(
            "SELECT name, sql FROM sqlite_schema WHERE type = 'trigger' ORDER BY rowid",
            (),
        )
        .await?;
    let mut saved = Vec::new();
    while let Some(row) = rows.next().await? {
        saved.push((row.get::<String>(0)?, row.get::<String>(1)?));
    }
    Ok(saved)
}

async fn exec(connection: &turso::Connection, sql: &str) -> TestResult {
    connection.execute(sql, ()).await.map_err(|error| {
        let report: Box<dyn std::error::Error> = format!("{error} while executing {sql}").into();
        report
    })?;
    Ok(())
}
