// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{sync::Arc, time::Duration};

use crate::{
    host_controller::loop_driver::polling::{
        PositivePollContext, assigned_population::reconcile, requested_acquire_tests::curl,
    },
    launch::{ImageAuthority, VerifiedWorkerImages},
};

use super::TestResult;
use super::fixture::{Case, REQUEST_ID, SECOND_REQUEST_ID, seed_one, seed_two};
use super::rows::{
    assert_first_unsent, assert_grant, assert_neighbor, assert_only_unsent,
    assert_unknown_then_unsent, authorization, flip_column, no_effect, recovered, reservation_row,
    reservation_state, uncertain,
};

const IMAGE_ID: &str = "sha256:4444444444444444444444444444444444444444444444444444444444444444";

async fn resume(
    case: &Case,
    prepared: &mut crate::host_controller::loop_driver::state::PreparedConnection,
    admission_ready: bool,
) -> TestResult<()> {
    super::fixture::resume_with_context(
        case.world.scope(),
        case.world.journal(),
        prepared,
        admission_ready,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_zero_already_assigned_records_returned_without_a_post() -> TestResult<()> {
    let case = seed_one(true, Some(0)).await?;
    let seeded = case.seeded(REQUEST_ID)?;
    assert_only_unsent(case.world.scope(), seeded, true).await?;
    let before = reservation_row(case.world.journal(), seeded.reservation).await?;
    let mut prepared = case.prepared(false)?;
    resume(&case, &mut prepared, true).await?;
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
    resume(&case, &mut prepared, true).await?;
    let posts = curl::posts()?;
    assert_eq!(posts.len(), 1);
    assert!(posts[0].contains(&format!("[{REQUEST_ID}]")), "{posts:?}");
    assert_grant(&case, REQUEST_ID).await?;
    assert_neighbor(&case.world).await?;
    resume(&case, &mut prepared, true).await?;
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
    resume(&case, &mut prepared, true).await?;
    assert_eq!(curl::posts()?.len(), 1);
    let row = authorization(&case.world, REQUEST_ID).await?;
    let (json, digest) = no_effect();
    assert_eq!(row.state, "no_effect");
    assert_eq!(row.json.as_deref(), Some(json.as_str()));
    assert_eq!(row.digest.as_deref(), Some(digest.as_str()));
    assert_eq!(reservation_state(&case, seeded).await?, "released");
    let snapshot = reservation_row(case.world.journal(), seeded.reservation).await?;
    resume(&case, &mut prepared, true).await?;
    assert_eq!(curl::posts()?.len(), 1);
    assert_eq!(
        reservation_row(case.world.journal(), seeded.reservation).await?,
        snapshot
    );
    assert_neighbor(&case.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_acquire_created_set_mismatch_fails_closed() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    let changed = case
        .world
        .journal()
        .connection()
        .await?
        .execute(
            "UPDATE connection_runtime_bindings SET set_ownership = 'adopted' WHERE connection_id = (SELECT connection_id FROM connection_request_authorizations WHERE request_id = ?1)",
            (REQUEST_ID,),
        )
        .await?;
    assert_eq!(changed, 1);
    assert!(
        case.world
            .scope()
            .requested_acquire_evidence()
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_admission_not_ready_skips_post() -> TestResult<()> {
    if curl::in_child() {
        return Box::pin(admission_not_ready()).await;
    }
    curl::rerun(
        concat!(
            module_path!(),
            "::requested_fence_admission_not_ready_skips_post"
        ),
        "grant",
    )
}

async fn admission_not_ready() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    let seeded = case.seeded(REQUEST_ID)?;
    let mut prepared = case.prepared(true)?;
    resume(&case, &mut prepared, false).await?;
    assert_eq!(curl::posts()?, Vec::<String>::new());
    let row = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    assert_eq!(row.fence, Some(0));
    assert_eq!(reservation_state(&case, seeded).await?, "reserved");
    assert_neighbor(&case.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_acquire_unknown_row_is_skipped_and_later_evidence_is_processed() -> TestResult<()>
{
    let case = seed_two(false, Some(0), true, Some(0)).await?;
    flip_column(&case.world, "source_digest", REQUEST_ID).await?;
    let second = case.seeded(SECOND_REQUEST_ID)?;
    assert_unknown_then_unsent(case.world.scope(), second, true).await?;
    let mut prepared = case.prepared(false)?;
    resume(&case, &mut prepared, true).await?;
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
    resume(&case, &mut prepared, true).await?;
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
    resume(&case, &mut prepared, true).await?;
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
