// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{sync::Arc, time::Duration};

use crate::{
    host_controller::loop_driver::polling::{
        PositivePollContext, assigned_population::reconcile, requested_acquire_tests::curl,
        requested_acquires,
    },
    launch::{ImageAuthority, VerifiedWorkerImages},
};

use super::TestResult;
use super::fixture::{Case, REQUEST_ID, SECOND_REQUEST_ID, seed_one, seed_two};
use super::rows::{
    assert_first_unsent, assert_grant, assert_neighbor, assert_no_evidence, assert_only_unsent,
    assert_unknown_only, assert_unknown_then_unsent, authorization, flip_column,
    mark_storage_initialization, no_effect, recovered, reservation_row, reservation_state,
    uncertain,
};

const IMAGE_ID: &str = "sha256:4444444444444444444444444444444444444444444444444444444444444444";

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_zero_already_assigned_records_returned_without_a_post() -> TestResult<()> {
    let case = seed_one(true, Some(0)).await?;
    let seeded = case.seeded(REQUEST_ID)?;
    assert_only_unsent(case.world.scope(), seeded, true).await?;
    let before = reservation_row(case.world.journal(), seeded.reservation).await?;
    let mut prepared = case.prepared(false)?;
    requested_acquires::resume(&mut prepared).await?;
    assert_grant(&case, REQUEST_ID).await?;
    assert_eq!(reservation_state(&case, seeded).await?, "reserved");
    assert_eq!(
        reservation_row(case.world.journal(), seeded.reservation).await?,
        before
    );
    recovered(seeded, &prepared.scope).await?;
    assert_neighbor(&case.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_zero_posts_the_request_once_and_stores_the_grant() -> TestResult<()> {
    if curl::in_child() {
        return Box::pin(posted_once()).await;
    }
    curl::rerun(
        concat!(
            module_path!(),
            "::requested_fence_zero_posts_the_request_once_and_stores_the_grant"
        ),
        "grant",
    )
}

async fn posted_once() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    let seeded = case.seeded(REQUEST_ID)?;
    assert_only_unsent(case.world.scope(), seeded, false).await?;
    let mut prepared = case.prepared(true)?;
    requested_acquires::resume(&mut prepared).await?;
    let posts = curl::posts()?;
    assert_eq!(posts.len(), 1);
    assert!(posts[0].contains(&format!("[{REQUEST_ID}]")), "{posts:?}");
    assert_grant(&case, REQUEST_ID).await?;
    assert_neighbor(&case.world).await?;
    requested_acquires::resume(&mut prepared).await?;
    assert_eq!(curl::posts()?.len(), 1);
    assert_grant(&case, REQUEST_ID).await?;
    assert_neighbor(&case.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_zero_empty_answer_releases_the_reservation_once() -> TestResult<()> {
    if curl::in_child() {
        return Box::pin(empty_answer()).await;
    }
    curl::rerun(
        concat!(
            module_path!(),
            "::requested_fence_zero_empty_answer_releases_the_reservation_once"
        ),
        "empty",
    )
}

async fn empty_answer() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    let seeded = case.seeded(REQUEST_ID)?;
    let mut prepared = case.prepared(true)?;
    requested_acquires::resume(&mut prepared).await?;
    assert_eq!(curl::posts()?.len(), 1);
    let row = authorization(&case.world, REQUEST_ID).await?;
    let (json, digest) = no_effect();
    assert_eq!(row.state, "no_effect");
    assert_eq!(row.json.as_deref(), Some(json.as_str()));
    assert_eq!(row.digest.as_deref(), Some(digest.as_str()));
    assert_eq!(reservation_state(&case, seeded).await?, "released");
    let snapshot = reservation_row(case.world.journal(), seeded.reservation).await?;
    requested_acquires::resume(&mut prepared).await?;
    assert_eq!(curl::posts()?.len(), 1);
    assert_eq!(
        reservation_row(case.world.journal(), seeded.reservation).await?,
        snapshot
    );
    assert_neighbor(&case.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_one_stays_requested_without_a_post() -> TestResult<()> {
    let case = seed_one(false, Some(1)).await?;
    let seeded = case.seeded(REQUEST_ID)?;
    assert_no_evidence(case.world.scope()).await?;
    let before = reservation_row(case.world.journal(), seeded.reservation).await?;
    let mut prepared = case.prepared(false)?;
    requested_acquires::resume(&mut prepared).await?;
    let row = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    assert_eq!(row.fence, Some(1));
    assert_eq!(reservation_state(&case, seeded).await?, "reserved");
    assert_eq!(
        reservation_row(case.world.journal(), seeded.reservation).await?,
        before
    );
    assert_neighbor(&case.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_zero_storage_initialization_does_not_post_or_release() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    let seeded = case.seeded(REQUEST_ID)?;
    mark_storage_initialization(&case.world, seeded).await?;
    assert_unknown_only(case.world.scope()).await?;
    let before = reservation_row(case.world.journal(), seeded.reservation).await?;
    let mut prepared = case.prepared(false)?;
    requested_acquires::resume(&mut prepared).await?;
    let row = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    assert_eq!(row.fence, Some(0));
    assert_eq!(reservation_state(&case, seeded).await?, "reserved");
    assert_eq!(
        reservation_row(case.world.journal(), seeded.reservation).await?,
        before
    );
    assert_neighbor(&case.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_source_digest_mismatch_does_not_post() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    flip_column(&case.world, "source_digest", REQUEST_ID).await?;
    assert_unknown_only(case.world.scope()).await?;
    stay_requested(&case).await
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_binding_digest_mismatch_does_not_post() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    flip_column(&case.world, "binding_digest", REQUEST_ID).await?;
    assert_unknown_only(case.world.scope()).await?;
    stay_requested(&case).await
}

async fn stay_requested(case: &Case) -> TestResult<()> {
    let seeded = case.seeded(REQUEST_ID)?;
    let before = reservation_row(case.world.journal(), seeded.reservation).await?;
    let mut prepared = case.prepared(false)?;
    requested_acquires::resume(&mut prepared).await?;
    let row = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    assert_eq!(row.fence, Some(0));
    assert_eq!(
        reservation_row(case.world.journal(), seeded.reservation).await?,
        before
    );
    assert_eq!(reservation_state(case, seeded).await?, "reserved");
    assert_neighbor(&case.world).await
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_acquire_unknown_row_is_skipped_and_later_evidence_is_processed() -> TestResult<()>
{
    let case = seed_two(false, Some(0), true, Some(0)).await?;
    flip_column(&case.world, "source_digest", REQUEST_ID).await?;
    let second = case.seeded(SECOND_REQUEST_ID)?;
    assert_unknown_then_unsent(case.world.scope(), second, true).await?;
    let mut prepared = case.prepared(false)?;
    requested_acquires::resume(&mut prepared).await?;
    let first = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(first.state, "requested");
    assert_eq!(first.fence, Some(0));
    assert_grant(&case, SECOND_REQUEST_ID).await?;
    assert_neighbor(&case.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_acquire_keychain_holds_first_item_and_continues() -> TestResult<()> {
    let case = seed_two(false, Some(0), true, Some(0)).await?;
    let first = case.seeded(REQUEST_ID)?;
    assert_first_unsent(case.world.scope(), first, false).await?;
    let mut prepared = case.prepared(false)?;
    requested_acquires::resume(&mut prepared).await?;
    let row = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    assert_eq!(row.fence, Some(0));
    assert_grant(&case, SECOND_REQUEST_ID).await?;
    assert_eq!(reservation_state(&case, first).await?, "reserved");
    assert_neighbor(&case.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_acquire_server_error_is_contained_and_later_evidence_is_processed()
-> TestResult<()> {
    if curl::in_child() {
        return Box::pin(server_error_continues()).await;
    }
    curl::rerun(
        concat!(
            module_path!(),
            "::requested_acquire_server_error_is_contained_and_later_evidence_is_processed"
        ),
        "429",
    )
}

async fn server_error_continues() -> TestResult<()> {
    let case = seed_two(false, Some(0), true, Some(0)).await?;
    let mut prepared = case.prepared(true)?;
    requested_acquires::resume(&mut prepared).await?;
    assert_eq!(curl::posts()?.len(), 1);
    let row = authorization(&case.world, REQUEST_ID).await?;
    let (json, digest) = uncertain();
    assert_eq!(row.state, "uncertain");
    assert_eq!(row.json.as_deref(), Some(json.as_str()));
    assert_eq!(row.digest.as_deref(), Some(digest.as_str()));
    assert_eq!(row.fence, Some(1));
    assert_grant(&case, SECOND_REQUEST_ID).await?;
    assert_neighbor(&case.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_acquire_reconcile_continues_past_failed_item() -> TestResult<()> {
    let case = seed_two(false, Some(0), true, Some(0)).await?;
    let seeded = case.seeded(REQUEST_ID)?;
    let mut prepared = case.prepared(false)?;
    prepared.assigned_total = Some(0);
    let config = case.world.host_config().await?;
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
    let context = PositivePollContext {
        config: &config,
        journal: &journal,
        docker: &docker,
        selected_engine: &selected_engine,
        worker_images: &images,
        state: state.as_path(),
        image_authority: &image_authority,
        admission_ready: true,
        retirement_budget: Duration::from_secs(120),
    };
    reconcile(&mut prepared, &context).await?;
    drop(listener);
    let row = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(row.state, "requested");
    assert_eq!(row.fence, Some(0));
    assert_eq!(reservation_state(&case, seeded).await?, "reserved");
    assert_grant(&case, SECOND_REQUEST_ID).await?;
    assert_neighbor(&case.world).await?;
    Ok(())
}
