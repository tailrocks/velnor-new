// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use crate::journal::AssignmentIdentity;

use super::TestResult;
use super::world::{self, REQUEST_ID, World};

mod lane;
mod rows;
use lane::{drive, resume};
use rows::{
    assert_grant, assert_neighbor, assert_unanswered, assert_unsent, authorization,
    authorization_on, column_digest, flip_digest, insert_neighbor, mark_storage_initialization,
    no_effect, recovered, reservation_for, reservation_row, reservation_state,
    reservation_state_on, rewind,
};

const NEIGHBOR: i64 = 11;

struct Prepared {
    world: World,
    request: AssignmentIdentity,
    reservation: i64,
    generation: u64,
    policy: String,
}

struct Authorization {
    state: String,
    json: Option<String>,
    digest: Option<String>,
    fence: Option<i64>,
}

#[derive(Default)]
struct Trace {
    posts: Vec<String>,
}

struct SharedAcquire {
    posts: Mutex<Vec<String>>,
    arrived: Mutex<mpsc::Sender<()>>,
    answer: Mutex<mpsc::Receiver<Vec<u8>>>,
}

struct Held {
    shared: Arc<SharedAcquire>,
    arrived: mpsc::Receiver<()>,
    answer: mpsc::Sender<Vec<u8>>,
}

struct HeldTransport {
    shared: Arc<SharedAcquire>,
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_zero_already_assigned_records_returned_without_a_post() -> TestResult<()> {
    let prepared = prepare(true, 0).await?;
    assert_unsent(prepared.world.scope(), prepared.reservation, true).await?;
    let mut trace = Trace::default();
    resume(
        prepared.world.scope(),
        &mut trace,
        prepared.world.queue_token(),
    )
    .await?;
    assert_eq!(trace.posts, [] as [String; 0]);
    assert_grant(&prepared).await?;
    assert_eq!(reservation_state(&prepared).await?, "reserved");
    recovered(&prepared).await?;
    assert_neighbor(&prepared.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_zero_posts_the_request_once_and_stores_the_grant() -> TestResult<()> {
    let prepared = prepare(false, 0).await?;
    let answer = format!(r#"{{"count":1,"value":[{REQUEST_ID}]}}"#);
    post_once(&prepared, answer.as_bytes()).await?;
    assert_grant(&prepared).await?;
    let mut later = Trace::default();
    resume(
        prepared.world.scope(),
        &mut later,
        prepared.world.queue_token(),
    )
    .await?;
    assert_eq!(later.posts, [] as [String; 0]);
    assert_neighbor(&prepared.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_one_stays_requested_without_a_post() -> TestResult<()> {
    let prepared = prepare(false, 1).await?;
    stay_requested(&prepared).await
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_null_after_v61_migration_stays_requested() -> TestResult<()> {
    let prepared = prepare(false, 0).await?;
    assert_eq!(
        authorization(&prepared.world, REQUEST_ID).await?.fence,
        Some(0)
    );
    let connection = prepared.world.journal().connection().await?;
    connection.execute("PRAGMA user_version = 61", ()).await?;
    let mut checkpoint = connection.query("PRAGMA wal_checkpoint(FULL)", ()).await?;
    let _ = checkpoint.next().await?;
    drop(checkpoint);
    drop(connection);
    let Prepared { world, .. } = prepared;
    let (path, root) = world.into_kept();
    let (journal, scope) = world::open_scope(&path).await?;
    let row = authorization_on(&journal, REQUEST_ID).await?;
    assert_eq!(row.fence, None);
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    let reservation = reservation_for(&journal).await?;
    let before = reservation_row(&journal, reservation).await?;
    let mut trace = Trace::default();
    resume(&scope, &mut trace, "queue-token").await?;
    assert_eq!(trace.posts, [] as [String; 0]);
    let after = authorization_on(&journal, REQUEST_ID).await?;
    assert_eq!(after.state, "requested");
    assert_eq!(after.fence, None);
    assert_eq!(reservation_row(&journal, reservation).await?, before);
    assert_eq!(
        reservation_state_on(&journal, reservation).await?,
        "reserved"
    );
    let neighbor = authorization_on(&journal, NEIGHBOR).await?;
    assert_eq!(neighbor.state, "requested");
    assert_eq!(neighbor.fence, None);
    drop(scope);
    drop(journal);
    let _ = std::fs::remove_dir_all(root);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_zero_storage_initialization_does_not_post_or_release() -> TestResult<()> {
    let prepared = prepare(false, 0).await?;
    mark_storage_initialization(&prepared).await?;
    stay_requested(&prepared).await
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_zero_empty_answer_releases_the_reservation_once() -> TestResult<()> {
    let prepared = prepare(false, 0).await?;
    post_once(&prepared, br#"{"count":0,"value":[]}"#).await?;
    let row = authorization(&prepared.world, REQUEST_ID).await?;
    let (json, digest) = no_effect();
    assert_eq!(row.state, "no_effect");
    assert_eq!(row.json.as_deref(), Some(json.as_str()));
    assert_eq!(row.digest.as_deref(), Some(digest.as_str()));
    assert_eq!(reservation_state(&prepared).await?, "released");
    let snapshot = reservation_row(prepared.world.journal(), prepared.reservation).await?;
    let mut later = Trace::default();
    resume(
        prepared.world.scope(),
        &mut later,
        prepared.world.queue_token(),
    )
    .await?;
    assert_eq!(later.posts, [] as [String; 0]);
    assert_eq!(
        reservation_row(prepared.world.journal(), prepared.reservation).await?,
        snapshot
    );
    assert_neighbor(&prepared.world).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_digest_mismatch_does_not_post() -> TestResult<()> {
    Box::pin(refuse_column("source_digest")).await?;
    Box::pin(refuse_column("binding_digest")).await
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_fence_overlapping_resumes_post_once() -> TestResult<()> {
    let prepared = prepare(false, 0).await?;
    let held = Held::new();
    let first = drive(prepared.world.another_scope().await?, held.shared.clone())?;
    let second = drive(prepared.world.another_scope().await?, held.shared.clone())?;
    held.wait().await?;
    assert_eq!(held.posts()?, vec![format!("[{REQUEST_ID}]")]);
    let mut first = Some(first);
    let mut second = Some(second);
    let started = Instant::now();
    let (early, late) = loop {
        if first
            .as_ref()
            .is_some_and(std::thread::JoinHandle::is_finished)
        {
            break (
                first.take().ok_or("first resume")?,
                second.take().ok_or("second resume")?,
            );
        }
        if second
            .as_ref()
            .is_some_and(std::thread::JoinHandle::is_finished)
        {
            break (
                second.take().ok_or("second resume")?,
                first.take().ok_or("first resume")?,
            );
        }
        if started.elapsed() > Duration::from_secs(8) {
            return Err("both resumes are still inside the acquire post".into());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    early.join().map_err(|error| format!("join: {error:?}"))??;
    assert_unanswered(&prepared).await?;
    held.deliver(format!(r#"{{"count":1,"value":[{REQUEST_ID}]}}"#).into_bytes());
    late.join().map_err(|error| format!("join: {error:?}"))??;
    assert_eq!(held.posts()?, vec![format!("[{REQUEST_ID}]")]);
    assert_grant(&prepared).await?;
    assert_neighbor(&prepared.world).await?;
    Ok(())
}

async fn prepare(assigned: bool, fence: i64) -> TestResult<Prepared> {
    let mut world = World::new(assigned).await?;
    let outcome = world.acquire().await?;
    let super::super::ScopedProvisioningOutcome::Acquired(acquired) = outcome else {
        return Err("seed did not record an acquired reservation".into());
    };
    let prepared = Prepared {
        request: acquired.request().clone(),
        reservation: acquired.reservation_id(),
        generation: acquired.authority_generation(),
        policy: acquired.authority_digest().to_owned(),
        world,
    };
    let accepted = prepared
        .world
        .scope()
        .acquired_recovery_candidate(
            &prepared.request,
            prepared.reservation,
            prepared.generation,
            &prepared.policy,
        )
        .await?
        .ok_or("acquired recovery rejected the seeded reservation")?;
    assert_eq!(accepted.reservation_id(), prepared.reservation);
    rewind(&prepared, fence).await?;
    insert_neighbor(&prepared.world).await?;
    assert!(
        prepared
            .world
            .scope()
            .acquired_recovery_candidate(
                &prepared.request,
                prepared.reservation,
                prepared.generation,
                &prepared.policy,
            )
            .await?
            .is_none()
    );
    let row = authorization(&prepared.world, REQUEST_ID).await?;
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    assert_eq!(row.fence, Some(fence));
    Ok(prepared)
}

async fn stay_requested(prepared: &Prepared) -> TestResult<()> {
    let before = reservation_row(prepared.world.journal(), prepared.reservation).await?;
    let mut trace = Trace::default();
    resume(
        prepared.world.scope(),
        &mut trace,
        prepared.world.queue_token(),
    )
    .await?;
    assert_eq!(trace.posts, [] as [String; 0]);
    let row = authorization(&prepared.world, REQUEST_ID).await?;
    assert_eq!(row.state, "requested");
    assert!(row.json.is_none() && row.digest.is_none());
    assert_eq!(
        reservation_row(prepared.world.journal(), prepared.reservation).await?,
        before
    );
    assert_eq!(reservation_state(prepared).await?, "reserved");
    assert_neighbor(&prepared.world).await
}

async fn post_once(prepared: &Prepared, answer: &[u8]) -> TestResult<()> {
    assert_unsent(prepared.world.scope(), prepared.reservation, false).await?;
    let held = Held::new();
    let worker = drive(prepared.world.another_scope().await?, held.shared.clone())?;
    if let Err(error) = held.wait().await {
        drop(held);
        let joined = worker.join().map_err(|join| format!("join: {join:?}"));
        return Err(format!("{error}; {joined:?}").into());
    }
    assert_eq!(held.posts()?, vec![format!("[{REQUEST_ID}]")]);
    assert_unanswered(prepared).await?;
    let mut quiet = Trace::default();
    resume(
        prepared.world.scope(),
        &mut quiet,
        prepared.world.queue_token(),
    )
    .await?;
    assert_eq!(quiet.posts, [] as [String; 0]);
    held.deliver(answer.to_vec());
    worker
        .join()
        .map_err(|error| format!("join: {error:?}"))??;
    Ok(())
}

async fn refuse_column(column: &str) -> TestResult<()> {
    let prepared = prepare(false, 0).await?;
    let current = column_digest(&prepared.world, column).await?;
    let flipped = flip_digest(&current);
    let connection = prepared.world.journal().connection().await?;
    let changed = connection
        .execute(
            &format!(
                "UPDATE connection_request_authorizations SET {column} = ?1 WHERE request_id = ?2"
            ),
            (flipped.as_str(), REQUEST_ID),
        )
        .await?;
    if changed != 1 {
        return Err("digest rewind did not update the authorization".into());
    }
    drop(connection);
    stay_requested(&prepared).await
}
