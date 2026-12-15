// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use super::execution_authorization::{
    EXECUTION_DECISION_STATE_GUARD, EXECUTION_DECISION_STATE_GUARD_BEFORE_ABANDON,
};
use super::sql_normalization::normalize;
use crate::journal::Journal;

type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

const WEAKENED_STATE_GUARD: &str = "CREATE TRIGGER IF NOT EXISTS execution_decision_state_guard BEFORE UPDATE ON connection_execution_decisions WHEN 0 BEGIN SELECT RAISE(ABORT, 'invalid execution decision transition'); END";

/// Versions whose journals a dropped trigger must keep from opening.
///
/// Versions 16 to 19 and 23 to 25 are excluded because origin/main accepts the
/// same tamper there too (measured by running this test over 16..=51 on main:
/// accepted at 16, 17, 18, 19, 23, 24, 25). A later migration reinstalls the
/// dropped trigger before any validator runs: `from_version_sixteen` and
/// `from_version_eighteen` call `provisioning::upgrade_transition_guards` and
/// the revision-trigger installers, `from_version_nineteen` replaces the
/// cleanup guards and installs the v20 revision triggers, and
/// `from_version_twenty_six` reruns `upgrade_transition_guards` and the
/// storage-root, publication and authorization upgrades. So the dropped
/// trigger is repaired, not accepted as tampered, on both main and this branch.
fn tampered_versions() -> impl Iterator<Item = i64> {
    (20..=22).chain(26..=51)
}

#[tokio::test]
async fn a_tampered_journal_at_any_historical_version_is_rejected_on_open() -> TestResult<()> {
    let directory = tempfile::tempdir()?;
    let live_directory = directory.path().join("live");
    std::fs::create_dir(&live_directory)?;
    let live = live_directory.join("journal.db");
    let mut accepted = Vec::new();
    for version in tampered_versions() {
        drop(
            Journal::open_unvalidated_historical_for_test(&live, version)
                .await
                .map_err(|error| format!("advance live to {version}: {error:?}"))?,
        );
        let tampered_directory = directory.path().join(format!("tampered-{version}"));
        std::fs::create_dir(&tampered_directory)?;
        for entry in std::fs::read_dir(&live_directory)? {
            let entry = entry?;
            std::fs::copy(entry.path(), tampered_directory.join(entry.file_name()))?;
        }
        let tampered = tampered_directory.join("journal.db");
        let journal = Journal::open_unvalidated_historical_for_test(&tampered, version)
            .await
            .map_err(|error| format!("reopen copy at {version}: {error:?}"))?;
        let connection = journal.connection().await?;
        let mut rows = connection
            .query(
                "SELECT name FROM sqlite_schema WHERE type='trigger' ORDER BY rowid DESC LIMIT 1",
                (),
            )
            .await?;
        let name: String = rows.next().await?.ok_or("no trigger")?.get(0)?;
        drop(rows);
        connection
            .execute(&format!("DROP TRIGGER {name}"), ())
            .await?;
        drop(connection);
        drop(journal);
        if Journal::open(&tampered).await.is_ok() {
            accepted.push(version);
        }
    }
    assert!(
        accepted.is_empty(),
        "tampered journals opened at {accepted:?}"
    );
    Ok(())
}

async fn create_v61_with_state_guard(path: &Path, guard_sql: Option<&str>) -> TestResult<()> {
    let journal = Journal::open_unvalidated_historical_for_test(path, 61).await?;
    let connection = journal.connection().await?;
    connection
        .execute("DROP TRIGGER execution_decision_state_guard", ())
        .await?;
    if let Some(sql) = guard_sql {
        connection.execute(sql, ()).await?;
    }
    drop(connection);
    drop(journal);
    Ok(())
}

async fn raw_version_and_state_guard(path: &Path) -> TestResult<(i64, Option<String>)> {
    let database = turso::Builder::new_local(path.to_str().ok_or("invalid journal path")?)
        .read_only(true)
        .build()
        .await?;
    let connection = database.connect()?;
    let mut rows = connection.query("PRAGMA user_version", ()).await?;
    let version = rows.next().await?.ok_or("version missing")?.get(0)?;
    drop(rows);
    let mut rows = connection
        .query(
            "SELECT sql FROM sqlite_schema WHERE type = 'trigger' AND name = 'execution_decision_state_guard'",
            (),
        )
        .await?;
    let guard = rows
        .next()
        .await?
        .map(|row| row.get::<String>(0))
        .transpose()?;
    Ok((version, guard))
}

#[tokio::test]
async fn a_v61_state_guard_that_is_missing_or_weakened_is_rejected_without_mutation()
-> TestResult<()> {
    let directory = tempfile::tempdir()?;
    for (name, guard) in [("missing", None), ("weakened", Some(WEAKENED_STATE_GUARD))] {
        let path = directory.path().join(format!("{name}.db"));
        create_v61_with_state_guard(&path, guard).await?;
        let before = raw_version_and_state_guard(&path).await?;
        assert_eq!(before.0, 61);
        assert_eq!(before.1.as_deref().map(normalize), guard.map(normalize));
        assert!(Journal::open(&path).await.is_err(), "{name} guard opened");
        assert_eq!(raw_version_and_state_guard(&path).await?, before);
    }
    Ok(())
}

#[tokio::test]
async fn the_exact_v61_state_guard_migrates_to_the_normalized_current_guard() -> TestResult<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("journal.db");
    create_v61_with_state_guard(&path, Some(EXECUTION_DECISION_STATE_GUARD_BEFORE_ABANDON)).await?;
    drop(Journal::open(&path).await?);
    let (version, guard) = raw_version_and_state_guard(&path).await?;
    assert_eq!(version, 62);
    assert_eq!(
        normalize(&guard.ok_or("state guard missing")?),
        normalize(EXECUTION_DECISION_STATE_GUARD)
    );
    Ok(())
}
