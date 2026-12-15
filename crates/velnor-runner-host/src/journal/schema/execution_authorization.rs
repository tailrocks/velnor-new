// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod ddl;
mod validation;

#[cfg(test)]
#[path = "execution_authorization/tests.rs"]
pub(super) mod tests;

pub(super) async fn bootstrap(
    connection: &turso::Connection,
) -> Result<(), crate::error::HostError> {
    ddl::bootstrap(connection).await
}

pub(super) async fn validate(
    connection: &turso::Connection,
) -> Result<(), crate::error::HostError> {
    ddl::validate_objects(connection).await?;
    validation::validate_rows(connection).await
}

pub(super) async fn validate_v53(
    connection: &turso::Connection,
) -> Result<(), crate::error::HostError> {
    ddl::validate_objects(connection).await?;
    replace_state_guard(connection).await?;
    ddl::validate_current_objects(connection).await?;
    validation::validate_rows(connection).await
}

pub(super) async fn upgrade_v28(
    connection: &turso::Connection,
) -> Result<(), crate::error::HostError> {
    ddl::upgrade_v28(connection).await
}

pub(super) async fn migrate_v52_to_v53(
    connection: &turso::Connection,
) -> Result<(), crate::error::HostError> {
    super::validate_persisted_schema_v52(connection).await?;
    ddl::upgrade_v53(connection).await?;
    connection
        .execute("PRAGMA user_version = 53", ())
        .await
        .map_err(|_| crate::error::HostError::Journal)?;
    super::validate_persisted_schema_v53(connection).await
}

pub(super) const EXECUTION_DECISION_STATE_GUARD: &str = "CREATE TRIGGER IF NOT EXISTS execution_decision_state_guard BEFORE UPDATE ON connection_execution_decisions WHEN NOT ((OLD.delivery_state = 'prepared' AND NEW.delivery_state IN ('requested', 'abandoned')) OR (OLD.delivery_state = 'requested' AND NEW.delivery_state IN ('delivered', 'uncertain')) OR (OLD.delivery_state = 'uncertain' AND NEW.delivery_state = 'abandoned' AND OLD.decision_file_inode IS NULL AND NEW.decision_file_inode IS NULL)) BEGIN SELECT RAISE(ABORT, 'invalid execution decision transition'); END";

pub(super) const EXECUTION_DECISION_STATE_GUARD_BEFORE_ABANDON: &str = "CREATE TRIGGER IF NOT EXISTS execution_decision_state_guard BEFORE UPDATE ON connection_execution_decisions WHEN NOT ((OLD.delivery_state = 'prepared' AND NEW.delivery_state IN ('requested', 'abandoned')) OR (OLD.delivery_state = 'requested' AND NEW.delivery_state IN ('delivered', 'uncertain'))) BEGIN SELECT RAISE(ABORT, 'invalid execution decision transition'); END";

pub(super) async fn replace_state_guard(
    connection: &turso::Connection,
) -> Result<(), crate::error::HostError> {
    connection
        .execute("DROP TRIGGER IF EXISTS execution_decision_state_guard", ())
        .await
        .map_err(|_| crate::error::HostError::Journal)?;
    connection
        .execute(EXECUTION_DECISION_STATE_GUARD, ())
        .await
        .map_err(|_| crate::error::HostError::Journal)?;
    Ok(())
}

pub(super) async fn migrate_v61_to_v62(
    connection: &turso::Connection,
) -> Result<(), crate::error::HostError> {
    validate(connection).await?;
    replace_state_guard(connection).await?;
    connection
        .execute("PRAGMA user_version = 62", ())
        .await
        .map_err(|_| crate::error::HostError::Journal)?;
    Ok(())
}
