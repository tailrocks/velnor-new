// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::journal::Journal;

use super::TestResult;
use super::fixture::{REQUEST_ID, reopen, reopened_prepared, seed_one};
use super::rows::{assert_no_evidence, authorization_on};

const COLUMNS: &str = "connection_id, scale_set_id, request_id, message_id, policy_mode, authority_model, binding_digest, source_digest, source_json, acquire_state, acquire_response_json, acquire_response_digest, started_message_id, started_event_digest, started_job_id, started_runner_id, started_runner_name, completed_message_id, completed_event_digest, completed_job_id, completed_result, completed_runner_id, completed_runner_name, completed_intent_id";

async fn v62_authorization_ddl(directory: &std::path::Path) -> TestResult<(String, Vec<String>)> {
    let path = directory.join("probe-v62.db");
    let journal = Journal::open_unvalidated_historical_for_test(&path, 62).await?;
    let connection = journal.connection().await?;
    let mut rows = connection
        .query(
            "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = 'connection_request_authorizations'",
            (),
        )
        .await?;
    let table: String = rows
        .next()
        .await?
        .ok_or("v62 authorization table")?
        .get(0)?;
    drop(rows);
    let mut rows = connection
        .query(
            "SELECT sql FROM sqlite_schema WHERE type = 'index' AND tbl_name = 'connection_request_authorizations' AND sql IS NOT NULL ORDER BY rowid",
            (),
        )
        .await?;
    let mut indexes = Vec::new();
    while let Some(row) = rows.next().await? {
        indexes.push(row.get::<String>(0)?);
    }
    Ok((table, indexes))
}

async fn checkpoint(connection: &turso::Connection) -> TestResult<()> {
    let mut rows = connection.query("PRAGMA wal_checkpoint(FULL)", ()).await?;
    let _ = rows.next().await?;
    Ok(())
}

async fn downgrade_authorization_table_to_v62(
    journal: &Journal,
    ddl: &(String, Vec<String>),
) -> TestResult<()> {
    let connection = journal.connection().await?;
    let suspended = suspend_schema_objects(&connection).await?;
    for index in [
        "connection_request_authorization_state",
        "connection_request_completion_intent",
    ] {
        connection
            .execute(&format!("DROP INDEX IF EXISTS {index}"), ())
            .await?;
    }
    let create = ddl.0.replacen(
        "connection_request_authorizations",
        "connection_request_authorizations_v62",
        1,
    );
    if create == ddl.0 {
        return Err("v62 table DDL did not name the authorization table".into());
    }
    connection.execute(&create, ()).await?;
    connection
        .execute(
            &format!(
                "INSERT INTO connection_request_authorizations_v62 ({COLUMNS}) SELECT {COLUMNS} FROM connection_request_authorizations"
            ),
            (),
        )
        .await?;
    connection
        .execute("DROP TABLE connection_request_authorizations", ())
        .await?;
    connection
        .execute(
            "ALTER TABLE connection_request_authorizations_v62 RENAME TO connection_request_authorizations",
            (),
        )
        .await?;
    for index in &ddl.1 {
        connection.execute(index, ()).await?;
    }
    for sql in suspended {
        connection.execute(&sql, ()).await?;
    }
    connection.execute("PRAGMA user_version = 62", ()).await?;
    checkpoint(&connection).await
}

async fn suspend_schema_objects(connection: &turso::Connection) -> TestResult<Vec<String>> {
    let mut rows = connection
        .query(
            "SELECT rowid, type, name, sql FROM sqlite_schema WHERE sql IS NOT NULL AND type IN ('trigger', 'view') ORDER BY rowid",
            (),
        )
        .await?;
    let mut chosen = Vec::new();
    while let Some(row) = rows.next().await? {
        chosen.push((
            row.get::<i64>(0)?,
            row.get::<String>(1)?,
            row.get::<String>(2)?,
            row.get::<String>(3)?,
        ));
    }
    drop(rows);
    for (_, kind, name, _) in chosen.iter().rev() {
        let verb = match kind.as_str() {
            "trigger" => "TRIGGER",
            "view" => "VIEW",
            _ => return Err("unexpected schema object".into()),
        };
        connection
            .execute(
                &format!("DROP {verb} \"{}\"", name.replace('"', "\"\"")),
                (),
            )
            .await?;
    }
    Ok(chosen.into_iter().map(|(_, _, _, sql)| sql).collect())
}

async fn version(journal: &Journal) -> TestResult<i64> {
    let mut rows = journal
        .connection()
        .await?
        .query("PRAGMA user_version", ())
        .await?;
    Ok(rows.next().await?.ok_or("version")?.get(0)?)
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_v62_migration_keeps_requested_row_unretried() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    let directory = tempfile::tempdir()?;
    let ddl = v62_authorization_ddl(directory.path()).await?;
    downgrade_authorization_table_to_v62(case.world.journal(), &ddl).await?;
    let (path, root) = case.world.into_kept();
    let result = Box::pin(migrated_row_stays_unretried(&path)).await;
    let _ = std::fs::remove_dir_all(root);
    result
}

async fn migrated_row_stays_unretried(path: &std::path::Path) -> TestResult<()> {
    let (journal, scope) = reopen(path).await?;
    assert_eq!(version(&journal).await?, 63);
    let row = authorization_on(&journal, REQUEST_ID).await?;
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    assert_eq!(row.fence, None);
    assert_no_evidence(&scope).await?;
    let mut prepared = reopened_prepared(&scope, false).await?;
    super::fixture::resume_with_context(&scope, &journal, &mut prepared, true).await?;
    let after = authorization_on(&journal, REQUEST_ID).await?;
    assert_eq!(after.state, "requested");
    assert!(after.json.is_none() && after.digest.is_none());
    assert_eq!(after.fence, None);
    assert_no_evidence(&scope).await?;
    drop(prepared);
    drop(scope);
    drop(journal);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_v62_migration_preserves_existing_acquire_dispatched() -> TestResult<()> {
    let case = seed_one(false, Some(1)).await?;
    let connection = case.world.journal().connection().await?;
    connection.execute("PRAGMA user_version = 62", ()).await?;
    checkpoint(&connection).await?;
    drop(connection);
    let (path, root) = case.world.into_kept();
    let result = Box::pin(preserved_fence_stays_unretried(&path)).await;
    let _ = std::fs::remove_dir_all(root);
    result
}

async fn preserved_fence_stays_unretried(path: &std::path::Path) -> TestResult<()> {
    let (journal, scope) = reopen(path).await?;
    assert_eq!(version(&journal).await?, 63);
    let row = authorization_on(&journal, REQUEST_ID).await?;
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    assert_eq!(row.fence, Some(1));
    assert_no_evidence(&scope).await?;
    let mut prepared = reopened_prepared(&scope, false).await?;
    super::fixture::resume_with_context(&scope, &journal, &mut prepared, true).await?;
    let after = authorization_on(&journal, REQUEST_ID).await?;
    assert_eq!(after.state, "requested");
    assert_eq!(after.fence, Some(1));
    assert_no_evidence(&scope).await?;
    drop(prepared);
    drop(scope);
    drop(journal);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_v62_migration_rejects_a_foreign_auth_schema_object() -> TestResult<()> {
    for kind in ["trigger", "view"] {
        let case = seed_one(false, Some(0)).await?;
        let directory = tempfile::tempdir()?;
        let ddl = v62_authorization_ddl(directory.path()).await?;
        downgrade_authorization_table_to_v62(case.world.journal(), &ddl).await?;
        let connection = case.world.journal().connection().await?;
        let sql = match kind {
            "trigger" => {
                "CREATE TRIGGER attacker_after_auth AFTER UPDATE ON connection_request_authorizations BEGIN SELECT 1; END"
            }
            "view" => {
                "CREATE VIEW attacker_auth_view AS SELECT request_id FROM connection_request_authorizations"
            }
            _ => return Err("unexpected kind".into()),
        };
        connection.execute(sql, ()).await?;
        checkpoint(&connection).await?;
        drop(connection);
        let (path, root) = case.world.into_kept();
        let result = Journal::open(&path).await;
        let _ = std::fs::remove_dir_all(root);
        assert!(
            matches!(result, Err(crate::error::HostError::Journal)),
            "{kind}: expected Journal error, got {result:?}"
        );
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_v63_authorized_row_with_dispatched_fence_is_rejected() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    let connection = case.world.journal().connection().await?;
    connection
        .execute("PRAGMA ignore_check_constraints = ON", ())
        .await?;
    let changed = connection
        .execute(
            "UPDATE connection_request_authorizations SET acquire_state = 'authorized', acquire_response_json = NULL, acquire_response_digest = NULL, acquire_dispatched = 1 WHERE request_id = ?1",
            (REQUEST_ID,),
        )
        .await?;
    connection
        .execute("PRAGMA ignore_check_constraints = OFF", ())
        .await?;
    assert_eq!(changed, 1);
    checkpoint(&connection).await?;
    drop(connection);
    let (path, root) = case.world.into_kept();
    let result = Journal::open(&path).await;
    let _ = std::fs::remove_dir_all(root);
    assert!(matches!(result, Err(crate::error::HostError::Journal)));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_v63_missing_acquire_dispatched_column_is_rejected() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    let directory = tempfile::tempdir()?;
    let ddl = v62_authorization_ddl(directory.path()).await?;
    downgrade_authorization_table_to_v62(case.world.journal(), &ddl).await?;
    let connection = case.world.journal().connection().await?;
    connection.execute("PRAGMA user_version = 63", ()).await?;
    checkpoint(&connection).await?;
    drop(connection);
    let (path, root) = case.world.into_kept();
    let result = Journal::open(&path).await;
    let _ = std::fs::remove_dir_all(root);
    assert!(matches!(result, Err(crate::error::HostError::Journal)));
    Ok(())
}
