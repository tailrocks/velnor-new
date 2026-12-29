// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{sync::Arc, time::Duration};

use crate::{
    controller_ipc::ControlState,
    host_controller::{
        loop_driver::polling::requested_acquire_tests::fixture::Case,
        loop_driver::{
            connection_poll::{
                ConnectionPollContext, fairness::FairnessTurn, poll_active_connections,
            },
            state::PreparedConnection,
        },
    },
    launch::{ImageAuthority, VerifiedWorkerImages},
};

use super::TestResult;
use super::curl;
use super::fixture::{REQUEST_ID, bind_session, seed_acquired, seed_authorized, seed_one};
use super::rows::{assert_grant, assert_neighbor, authorization, recovered, reservation_state};

const IMAGE_ID: &str = "sha256:4444444444444444444444444444444444444444444444444444444444444444";

async fn poll_case(
    case: &Case,
    connections: &mut Vec<PreparedConnection>,
    admission_ready: bool,
) -> TestResult<()> {
    let config = case.world.host_config().await?;
    let control = ControlState::new(&config);
    let selected_engine = case.world.engine().clone();
    let journal = case.world.journal().clone();
    let state = case.world.state_dir();
    let images =
        VerifiedWorkerImages::for_test(&selected_engine, &"1".repeat(40), IMAGE_ID, IMAGE_ID)?;
    let docker_dir = tempfile::tempdir()?;
    let socket = docker_dir.path().join("docker.sock");
    let listener = tokio::net::UnixListener::bind(&socket)?;
    let docker = crate::docker_client::connect_unix(&socket.to_string_lossy())?;
    let image_authority = Arc::new(ImageAuthority::parse("token")?);
    let context = ConnectionPollContext {
        config: &config,
        journal: &journal,
        docker: &docker,
        selected_engine: &selected_engine,
        worker_images: &images,
        state: state.as_path(),
        image_authority: &image_authority,
        admission_ready,
        control_state: &control,
        retirement_budget: Duration::from_secs(120),
    };
    poll_active_connections(context, &[], connections, FairnessTurn::new(true, false)).await?;
    drop(listener);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn redelivered_offer_resumes_owned_requested_acquire_after_restart() -> TestResult<()> {
    if curl::in_child() {
        return Box::pin(redelivered_offer()).await;
    }
    curl::rerun_with(
        concat!(
            module_path!(),
            "::redelivered_offer_resumes_owned_requested_acquire_after_restart"
        ),
        "poll",
        include_str!("poll_curl.sh"),
    )
}

async fn redelivered_offer() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    let seeded = case.seeded(REQUEST_ID)?;
    let mut prepared = case.prepared(true)?;
    bind_session(&mut prepared).await?;
    let mut connections = vec![prepared];
    poll_case(&case, &mut connections, true).await?;
    assert_eq!(connections.len(), 1);
    let calls = curl::posts()?;
    assert!(
        calls
            .iter()
            .any(|line| line.starts_with("GET https://actions.test/queue")),
        "queue poll missing: {calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|line| line.trim_end() == "DELETE https://actions.test/queue/9"),
        "queue ack missing: {calls:?}"
    );
    let acquire: Vec<_> = calls
        .iter()
        .filter(|line| line.starts_with("POST ") && line.contains("/acquirejobs"))
        .collect();
    assert_eq!(acquire.len(), 1, "acquire posts: {calls:?}");
    assert!(
        acquire[0].contains(&format!("[{REQUEST_ID}]")),
        "{acquire:?}"
    );
    assert_grant(&case, REQUEST_ID).await?;
    let row = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(row.state, "acquired");
    assert_eq!(reservation_state(&case, seeded).await?, "reserved");
    assert_neighbor(&case.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn second_envelope_authorized_offer_is_acknowledged_after_message_id_changes()
-> TestResult<()> {
    if curl::in_child() {
        return Box::pin(second_envelope_authorized()).await;
    }
    curl::rerun_with_env(
        concat!(
            module_path!(),
            "::second_envelope_authorized_offer_is_acknowledged_after_message_id_changes"
        ),
        "poll",
        include_str!("poll_curl.sh"),
        &[("VELNOR_REQUESTED_ACQUIRE_MESSAGE_IDS", "9,10")],
    )
}

async fn second_envelope_authorized() -> TestResult<()> {
    let case = seed_authorized().await?;
    let before = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(before.message_id, 9);
    assert_eq!(before.state, "authorized");
    assert!(before.json.is_none() && before.digest.is_none());
    let mut prepared = case.prepared(true)?;
    bind_session(&mut prepared).await?;
    let mut connections = vec![prepared];
    poll_case(&case, &mut connections, false).await?;
    let first = curl::posts()?;
    assert!(
        first
            .iter()
            .any(|line| line.starts_with("GET https://actions.test/queue")),
        "queue poll missing: {first:?}"
    );
    assert!(
        first
            .iter()
            .any(|line| line.trim_end() == "DELETE https://actions.test/queue/9"),
        "first queue ack missing: {first:?}"
    );
    assert!(
        !first
            .iter()
            .any(|line| line.trim_end() == "DELETE https://actions.test/queue/10"),
        "second ack happened too early: {first:?}"
    );
    assert!(
        !first.iter().any(|line| line.starts_with("POST ")),
        "unexpected POST: {first:?}"
    );
    let after_first = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(after_first.message_id, 9);
    assert_eq!(after_first.state, "authorized");
    assert!(after_first.json.is_none() && after_first.digest.is_none());
    poll_case(&case, &mut connections, false).await?;
    let calls = curl::posts()?;
    assert!(
        calls
            .iter()
            .filter(|line| line.starts_with("GET https://actions.test/queue"))
            .count()
            >= 2,
        "second queue poll missing: {calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|line| line.trim_end() == "DELETE https://actions.test/queue/10"),
        "second queue ack missing: {calls:?}"
    );
    assert!(
        !calls.iter().any(|line| line.starts_with("POST ")),
        "unexpected POST: {calls:?}"
    );
    let after_second = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(after_second.message_id, 9);
    assert_eq!(after_second.state, "authorized");
    assert!(after_second.json.is_none() && after_second.digest.is_none());
    assert_neighbor(&case.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn acquired_row_redelivered_in_later_envelope_is_acknowledged_and_recoverable()
-> TestResult<()> {
    if curl::in_child() {
        return Box::pin(acquired_row_later_envelope()).await;
    }
    curl::rerun_with_env(
        concat!(
            module_path!(),
            "::acquired_row_redelivered_in_later_envelope_is_acknowledged_and_recoverable"
        ),
        "poll",
        include_str!("poll_curl.sh"),
        &[("VELNOR_REQUESTED_ACQUIRE_MESSAGE_IDS", "10")],
    )
}

async fn acquired_row_later_envelope() -> TestResult<()> {
    let case = seed_acquired().await?;
    let seeded = case.seeded(REQUEST_ID)?;
    let before = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(before.message_id, 9);
    assert_eq!(before.state, "acquired");
    assert!(before.json.is_some() && before.digest.is_some());
    assert_eq!(reservation_state(&case, seeded).await?, "reserved");
    recovered(seeded, &case.world.scope()).await?;
    let mut prepared = case.prepared(true)?;
    bind_session(&mut prepared).await?;
    let mut connections = vec![prepared];
    poll_case(&case, &mut connections, true).await?;
    let calls = curl::posts()?;
    assert!(
        calls
            .iter()
            .any(|line| line.starts_with("GET https://actions.test/queue")),
        "queue poll missing: {calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|line| line.trim_end() == "DELETE https://actions.test/queue/10"),
        "queue ack missing: {calls:?}"
    );
    let acquire: Vec<_> = calls
        .iter()
        .filter(|line| line.starts_with("POST ") && line.contains("/acquirejobs"))
        .collect();
    assert!(acquire.is_empty(), "unexpected acquire posts: {calls:?}");
    assert_grant(&case, REQUEST_ID).await?;
    assert_eq!(reservation_state(&case, seeded).await?, "reserved");
    let prepared = connections.pop().ok_or("connection")?;
    recovered(seeded, &prepared.scope).await?;
    assert_neighbor(&case.world).await?;
    Ok(())
}
