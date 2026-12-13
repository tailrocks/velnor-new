// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use rustix::fs::{FlockOperation, flock};

use super::Broker;
use super::cache::CacheOwner;
use super::layout::owner_lock_name;
use super::tests::{BRANCH, Fixture, failed, published, upload};
use super::tests_abandon::open_lock;
use super::tests_entry::BOUND;

type Gate = Arc<(Mutex<bool>, Condvar)>;

fn owner_lock_is_held(locks: &Path) -> bool {
    std::fs::read_dir(locks)
        .into_iter()
        .flatten()
        .flatten()
        .any(|item| {
            item.file_name().to_string_lossy().starts_with("owner-")
                && std::fs::File::open(item.path()).is_ok_and(|file| {
                    flock(&file, FlockOperation::NonBlockingLockExclusive).is_err()
                })
        })
}

fn parking_while_locked(
    locks: PathBuf,
    parked: mpsc::Sender<()>,
    gate: Gate,
) -> super::layout::Clock {
    Arc::new(move || {
        if owner_lock_is_held(&locks) {
            let _ = parked.send(());
            let (open, signal) = &*gate;
            let mut open = open
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            while !*open {
                open = signal
                    .wait(open)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        }
        1_800_000_000
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_for_one_owner_does_not_wait_for_another_owners_eviction() -> Result<()> {
    let (parked, arrived) = mpsc::channel();
    let gate: Gate = Arc::new((Mutex::new(false), Condvar::new()));
    let fixture = Fixture::with(BRANCH, |broker| broker)?;
    let locks = fixture.root().join("locks");
    let evicting = Broker::new(fixture.facts.clone(), fixture.root())
        .with_clock(parking_while_locked(locks, parked, gate.clone()));
    let first = tokio::spawn(async move { upload(&evicting, "k-a", &[b'x'; 10]).await });
    tokio::task::spawn_blocking(move || arrived.recv_timeout(BOUND)).await??;
    let mut elsewhere = fixture.facts.clone();
    elsewhere.repository_id = NonZeroU64::MIN.saturating_add(fixture.facts.repository_id.get());
    let writer = Broker::new(elsewhere, fixture.root()).with_lock_wait(Duration::from_secs(2));
    let second = tokio::time::timeout(BOUND, upload(&writer, "k-b", &[b'x'; 10])).await;
    *gate
        .0
        .lock()
        .map_err(|_| anyhow::anyhow!("the gate is poisoned"))? = true;
    gate.1.notify_all();
    let first = first.await.context("the first save panicked")?;
    assert!(
        published(&second?),
        "the other owner's save did not complete"
    );
    assert!(published(&first), "{first:?}");
    Ok(())
}

#[tokio::test]
async fn saves_of_one_owner_still_serialize() -> Result<()> {
    let fixture = Fixture::with(BRANCH, |broker| {
        broker.with_lock_wait(Duration::from_millis(300))
    })?;
    let held = open_lock(&fixture, &owner_lock_name(&CacheOwner::of(&fixture.facts)))?;
    flock(&held, FlockOperation::NonBlockingLockExclusive)?;
    let response = tokio::time::timeout(BOUND, fixture.upload("k-1", &[b'x'; 10])).await?;
    failed(&response, "timed out waiting for the cache owner lock");
    fixture.assert_nothing_published();
    drop(held);
    Ok(())
}

#[tokio::test]
async fn the_lock_file_of_the_store_wide_lock_is_removed_on_the_next_save() -> Result<()> {
    let fixture = Fixture::new()?;
    let legacy = open_lock(&fixture, "store")?;
    drop(legacy);
    let path = fixture.root().join("locks").join("store");
    assert!(path.exists());
    let response = fixture.upload("k-1", &[b'x'; 10]).await;
    assert!(published(&response), "{response:?}");
    assert!(!path.exists());
    Ok(())
}
