// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use super::ConnectionId;
use crate::error::HostError;
use crate::journal::execution_authorization::UNRESOLVED_DECISION_SQL;

const JOURNAL_FILE: &str = "launch.db";
const DECISION_TABLE_SQL: &str = "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'connection_execution_decisions'";

pub(super) fn ensure_settled(state: &Path, connection_id: &ConnectionId) -> Result<(), HostError> {
    let path = state.join(JOURNAL_FILE);
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_file() => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Ok(_) | Err(_) => return Err(HostError::Path),
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|_| HostError::Journal)?;
    if runtime.block_on(unsettled(&path, connection_id))? {
        Err(HostError::JobAuthorityRotationHeld)
    } else {
        Ok(())
    }
}

async fn unsettled(path: &Path, connection_id: &ConnectionId) -> Result<bool, HostError> {
    let text = path.to_str().ok_or(HostError::Path)?;
    let database = turso::Builder::new_local(text)
        .read_only(true)
        .build()
        .await
        .map_err(|_| HostError::Journal)?;
    let connection = database.connect().map_err(|_| HostError::Journal)?;
    if count(&connection, DECISION_TABLE_SQL, ()).await? == 0 {
        return Ok(false);
    }
    Ok(count(
        &connection,
        UNRESOLVED_DECISION_SQL,
        [connection_id.as_str()],
    )
    .await?
        != 0)
}

async fn count(
    connection: &turso::Connection,
    sql: &str,
    params: impl turso::IntoParams,
) -> Result<i64, HostError> {
    let mut rows = connection
        .query(sql, params)
        .await
        .map_err(|_| HostError::Journal)?;
    rows.next()
        .await
        .map_err(|_| HostError::Journal)?
        .ok_or(HostError::Journal)?
        .get::<i64>(0)
        .map_err(|_| HostError::Journal)
}
