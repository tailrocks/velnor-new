// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{sync::Arc, time::Duration};

use crate::{
    controller_ipc::ControlState,
    host_controller::loop_driver::connection_poll::{
        ConnectionPollContext, fairness::FairnessTurn, poll_active_connections,
    },
    launch::{ImageAuthority, VerifiedWorkerImages},
};

use super::TestResult;
use super::curl;
use super::fixture::{REQUEST_ID, seed_one};
use super::rows::{assert_grant, assert_neighbor, authorization, reservation_state};

const IMAGE_ID: &str = "sha256:4444444444444444444444444444444444444444444444444444444444444444";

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
    let nonce = "0123456789abcdef0123456789abcdef";
    prepared.scope.prepare_session_create(nonce).await?;
    let claim = prepared
        .scope
        .claim_session_create(nonce)
        .await?
        .ok_or("session claim")?;
    let bound = prepared
        .scope
        .record_created_session(&claim, "session-test", 1)
        .await?;
    prepared.session_intent = bound.intent_id();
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
        admission_ready: true,
        control_state: &control,
        retirement_budget: Duration::from_secs(120),
    };
    let mut connections = vec![prepared];
    poll_active_connections(
        context,
        &[],
        &mut connections,
        FairnessTurn::new(true, false),
    )
    .await?;
    drop(listener);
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
            .any(|line| line.starts_with("DELETE https://actions.test/queue/9")),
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
