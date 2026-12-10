// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use rustix::fs::{FlockOperation, flock};

use super::cache::{CacheOwner, MARKER, owner_hash};
use super::incoming::Upload;
use super::layout::Clock;
use super::layout::owner_lock_name;
use super::publish::{Target, publish};
use super::tests::{BRANCH, Fixture, failed, published, version};
use super::tests_entry::{BOUND, scope_name};

const ENTRY: usize = 100;
const BUDGET: u64 = 150;

fn prepared(fixture: &Fixture) -> Result<(Arc<Upload>, File, Target)> {
    prepared_of(fixture, ENTRY)
}

fn prepared_of(fixture: &Fixture, size: usize) -> Result<(Arc<Upload>, File, Target)> {
    let layout = &fixture.broker.layout;
    let (upload, mut data) = layout.create_incoming(&layout.next_name())?;
    data.write_all(&vec![b'x'; size])?;
    let target = Target {
        owner: CacheOwner::of(&fixture.facts),
        scope: fixture
            .facts
            .cache_write_scope()
            .map_err(|denied| anyhow!("{denied}"))?,
        key: "k-new".to_owned(),
        version: version(),
    };
    Ok((upload, data, target))
}

type Arming = (Arc<AtomicBool>, Arc<AtomicBool>, Clock);

fn arming_clock() -> Arming {
    let tripped = Arc::new(AtomicBool::new(false));
    let armed = Arc::new(AtomicBool::new(false));
    let (trip, arm) = (tripped.clone(), armed.clone());
    let reads = AtomicUsize::new(0);
    let clock: Clock = Arc::new(move || {
        if arm.load(Ordering::SeqCst) && reads.fetch_add(1, Ordering::SeqCst) > 0 {
            trip.store(true, Ordering::SeqCst);
        }
        1_800_000_000
    });
    (tripped, armed, clock)
}

pub(super) fn open_lock(fixture: &Fixture, name: &str) -> Result<File> {
    let locks = fixture.root().join("locks");
    fs::create_dir_all(&locks)?;
    Ok(OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(locks.join(name))?)
}

#[test]
fn a_publish_abandoned_while_it_made_room_never_installs_its_entry() -> Result<()> {
    let tripped = Arc::new(AtomicBool::new(false));
    let trip = tripped.clone();
    let reads = AtomicUsize::new(0);
    let fixture = Fixture::with(BRANCH, |broker| {
        broker.with_clock(Arc::new(move || {
            if reads.fetch_add(1, Ordering::SeqCst) > 0 {
                trip.store(true, Ordering::SeqCst);
            }
            1_800_000_000
        }))
    })?;
    let (upload, data, target) = prepared(&fixture)?;
    let response = publish(&fixture.broker.layout, &target, &upload, &data, &tripped);
    failed(&response, "abandoned before it was committed");
    fixture.assert_nothing_published();
    fixture.assert_no_leftover();
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_publish_abandoned_while_it_evicted_leaves_every_listed_entry() -> Result<()> {
    let (tripped, armed, clock) = arming_clock();
    let fixture = Fixture::with(BRANCH, |broker| broker.with_budget(250).with_clock(clock))?;
    for key in ["k-old-a", "k-old-b"] {
        let response = fixture.upload(key, &[b'x'; ENTRY]).await;
        assert!(published(&response), "{response:?}");
    }
    let (upload, data, target) = prepared_of(&fixture, 200)?;
    armed.store(true, Ordering::SeqCst);
    let response = publish(&fixture.broker.layout, &target, &upload, &data, &tripped);
    failed(&response, "abandoned before it evicted an entry");
    for key in ["k-old-a", "k-old-b"] {
        assert!(fixture.entry(key)?.join(MARKER).is_file(), "{key}");
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_publish_abandoned_while_it_waited_for_the_owner_lock_evicts_nothing() -> Result<()> {
    let fixture = Fixture::with(BRANCH, |broker| broker.with_budget(BUDGET))?;
    let response = fixture.upload("k-old", &[b'x'; ENTRY]).await;
    assert!(published(&response), "{response:?}");
    let (upload, data, target) = prepared(&fixture)?;
    let abandoned = AtomicBool::new(false);
    let store = open_lock(&fixture, &owner_lock_name(&target.owner))?;
    flock(&store, FlockOperation::NonBlockingLockExclusive)?;
    let scope = open_lock(&fixture, &scope_name(&fixture)?)?;
    let response = std::thread::scope(|threads| {
        let publishing =
            threads.spawn(|| publish(&fixture.broker.layout, &target, &upload, &data, &abandoned));
        let started = Instant::now();
        while started.elapsed() < BOUND
            && flock(&scope, FlockOperation::NonBlockingLockExclusive).is_ok()
        {
            let _ = flock(&scope, FlockOperation::Unlock);
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(100));
        abandoned.store(true, Ordering::SeqCst);
        drop(store);
        publishing.join()
    });
    let response = response.map_err(|_| anyhow!("the publish thread panicked"))?;
    failed(&response, "abandoned");
    assert!(fixture.entry("k-old")?.join(MARKER).is_file());
    Ok(())
}

#[test]
fn abandoned_publish_retires_its_empty_scope() -> Result<()> {
    let fixture = Fixture::new()?;
    let (upload, data, target) = prepared(&fixture)?;
    let abandoned = AtomicBool::new(true);
    let response = publish(&fixture.broker.layout, &target, &upload, &data, &abandoned);
    failed(&response, "abandoned before it was sealed");
    let owner = fixture
        .root()
        .join("cache")
        .join("v1")
        .join(owner_hash(&target.owner));
    let scopes: Vec<_> = fs::read_dir(&owner)?.collect::<Result<_, _>>()?;
    assert!(scopes.is_empty(), "{scopes:?}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_publish_abandoned_while_it_numbered_the_entry_never_installs_it() -> Result<()> {
    let (tripped, armed, clock) = arming_clock();
    let fixture = Fixture::with(BRANCH, |broker| broker.with_clock(clock))?;
    let response = fixture.upload("k-old", &[b'x'; ENTRY]).await;
    assert!(published(&response), "{response:?}");
    let (upload, data, target) = prepared(&fixture)?;
    armed.store(true, Ordering::SeqCst);
    let response = publish(&fixture.broker.layout, &target, &upload, &data, &tripped);
    failed(&response, "abandoned before it numbered the entry");
    assert!(fixture.entry("k-old")?.join(MARKER).is_file());
    Ok(())
}
