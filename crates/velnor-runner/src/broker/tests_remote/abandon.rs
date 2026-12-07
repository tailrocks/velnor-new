// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use anyhow::{Result, anyhow};

use super::super::proto::Response;
use super::super::tests::{BRANCH, TAR, facts_of, version, write_all};
use super::super::tests_entry::{hold_the_lock, wait_until};
use super::{Side, bounded, touch};

#[tokio::test]
async fn an_abandoned_remote_seal_stops_waiting_for_the_lock_and_publishes_nothing() -> Result<()> {
    let side = Side::remote(facts_of(BRANCH)?).await?;
    let _lock = hold_the_lock(&side.fixture)?;
    let mut upload = side
        .store
        .begin_cache("k-1", &version())
        .await
        .map_err(|response| anyhow!("{response:?}"))?;
    let count = write_all(&mut upload, TAR.to_vec()).await?;
    let abandoned = tokio::time::timeout(Duration::from_millis(200), upload.seal(count));
    assert!(abandoned.await.is_err());
    wait_until("the abandoned remote seal to clean its upload", || {
        side.fixture.incoming_names().is_empty()
    })
    .await?;
    side.fixture.assert_nothing_published();
    Ok(())
}

#[tokio::test]
async fn a_cancelled_remote_seal_ends_the_connection_and_every_later_call_fails() -> Result<()> {
    let side = Side::remote(facts_of(BRANCH)?).await?;
    let _lock = hold_the_lock(&side.fixture)?;
    let mut upload = side
        .store
        .begin_cache("k-1", &version())
        .await
        .map_err(|response| anyhow!("{response:?}"))?;
    let count = write_all(&mut upload, TAR.to_vec()).await?;
    let abandoned = tokio::time::timeout(Duration::from_millis(200), upload.seal(count));
    assert!(abandoned.await.is_err());
    wait_until("the cancelled seal to clean its upload", || {
        side.fixture.incoming_names().is_empty()
    })
    .await?;
    for _ in 0..2 {
        let later = bounded("the later call", touch(&side.store, "k-1")).await;
        assert!(
            matches!(&later, Response::Failed { message } if message.contains("broker")),
            "{later:?}"
        );
    }
    Ok(())
}
