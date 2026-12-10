// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{File, TryLockError};
use std::os::unix::fs::MetadataExt;
use std::os::unix::fs::symlink;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use super::Held;

fn is_locked(path: &std::path::Path) -> bool {
    let file = File::open(path).expect("open the lock file");
    matches!(file.try_lock(), Err(TryLockError::WouldBlock))
}

fn is_regular_file(path: &std::path::Path) -> bool {
    std::fs::symlink_metadata(path)
        .expect("inspect lock entry")
        .is_file()
}

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("velnor-held-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).expect("create scratch directory");
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn a_cleanup_that_outlives_its_future_keeps_the_lock_until_it_returns() {
    let path = std::env::temp_dir().join(format!("velnor-held-{}", std::process::id()));
    let held = Held::acquire(&path).await.expect("acquire");
    let (started, running) = mpsc::channel();
    let (finish, finished) = mpsc::channel::<()>();
    let cleanup = tokio::spawn({
        let held = held.clone();
        async move {
            held.blocking(move || {
                started.send(()).expect("announce");
                let _ = finished.recv();
            })
            .await
        }
    });
    tokio::task::spawn_blocking(move || running.recv())
        .await
        .expect("join")
        .expect("the cleanup started");
    cleanup.abort();
    let _ = cleanup.await;
    drop(held);
    assert!(is_locked(&path), "the lock was released under the cleanup");
    finish.send(()).expect("let the cleanup return");
    let deadline = Instant::now() + Duration::from_secs(10);
    while is_locked(&path) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let released = !is_locked(&path);
    let _ = std::fs::remove_file(&path);
    assert!(released, "the lock was never released");
}

#[tokio::test]
async fn a_lock_entry_that_is_not_a_regular_file_is_replaced() {
    let root = Scratch::new("replaced");
    let path = root.path().join("mirror.lock");
    std::fs::create_dir(&path).expect("create lock directory");
    std::fs::write(path.join("entry"), "data").expect("write lock directory entry");
    let held = Held::acquire(&path).await.expect("replace lock directory");
    assert!(is_regular_file(&path));
    assert!(is_locked(&path));
    drop(held);
    std::fs::remove_file(&path).expect("remove lock file");
    symlink(root.path().join("target-directory"), &path).expect("create directory symlink");
    std::fs::create_dir(root.path().join("target-directory")).expect("create target directory");
    let held = Held::acquire(&path)
        .await
        .expect("replace directory symlink");
    assert!(is_regular_file(&path));
    assert!(is_locked(&path));
    assert!(root.path().join("target-directory").is_dir());
    drop(held);
    std::fs::remove_file(&path).expect("remove lock file");
    symlink(root.path().join("missing-target"), &path).expect("create dangling symlink");
    let _held = Held::acquire(&path)
        .await
        .expect("replace dangling symlink");
    assert!(is_regular_file(&path));
    assert!(is_locked(&path));
}

#[tokio::test]
async fn a_symlinked_lock_entry_target_is_left_alone() {
    let root = Scratch::new("left-alone");
    let target_directory = root.path().join("target-directory");
    std::fs::create_dir(&target_directory).expect("create target directory");
    let target = target_directory.join("target");
    std::fs::write(&target, "preserved").expect("write target");
    let path = root.path().join("mirror.lock");
    symlink(&target, &path).expect("create file symlink");
    let held = Held::acquire(&path).await.expect("replace lock symlink");
    assert!(is_regular_file(&path));
    assert_eq!(
        std::fs::read_to_string(&target).expect("read target"),
        "preserved"
    );
    assert!(is_locked(&path));
    drop(held);
}

#[tokio::test]
async fn a_regular_lock_entry_is_kept() {
    let root = Scratch::new("kept");
    let path = root.path().join("mirror.lock");
    std::fs::write(&path, "existing").expect("write regular lock");
    let before = std::fs::metadata(&path).expect("inspect regular lock");
    let held = Held::acquire(&path).await.expect("acquire regular lock");
    let after = std::fs::metadata(&path).expect("inspect acquired lock");
    assert_eq!(before.ino(), after.ino());
    assert_eq!(
        std::fs::read_to_string(&path).expect("read lock"),
        "existing"
    );
    assert!(is_locked(&path));
    drop(held);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn concurrent_repairs_of_one_bad_lock_entry_never_both_hold_a_lock() {
    for round in 0..40 {
        let root = Scratch::new(&format!("raced-{round}"));
        let path = root.path().join("mirror.lock");
        std::fs::create_dir(&path).expect("create lock directory");
        let holders = Arc::new(AtomicUsize::new(0));
        let callers: Vec<_> = (0..6)
            .map(|_| {
                let path = path.clone();
                let holders = Arc::clone(&holders);
                tokio::spawn(async move {
                    let held = Held::acquire(&path).await.expect("acquire");
                    let concurrent = holders.fetch_add(1, Ordering::SeqCst) + 1;
                    for _ in 0..20 {
                        tokio::task::yield_now().await;
                    }
                    holders.fetch_sub(1, Ordering::SeqCst);
                    drop(held);
                    concurrent
                })
            })
            .collect();
        for caller in callers {
            let concurrent = tokio::time::timeout(Duration::from_secs(30), caller)
                .await
                .expect("every caller gets the lock in turn")
                .expect("join");
            assert_eq!(
                concurrent, 1,
                "round {round}: more than one caller holds the lock"
            );
        }
    }
}

#[test]
fn a_cancelled_acquire_keeps_the_directory_lock_until_its_repair_ends() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .expect("build runtime");
    runtime.block_on(async {
        let root = Scratch::new("cancelled");
        let path = root.path().join("mirror.lock");
        let (occupied, occupying) = tokio::sync::oneshot::channel();
        let (release_first, first_released) = mpsc::channel::<()>();
        let first = tokio::task::spawn_blocking(move || {
            occupied.send(()).expect("announce");
            let _ = first_released.recv();
        });
        occupying.await.expect("the blocking thread is occupied");
        let acquire = tokio::spawn({
            let path = path.clone();
            async move { Held::acquire(&path).await }
        });
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        let (reached, reaching) = tokio::sync::oneshot::channel();
        let (release_second, second_released) = mpsc::channel::<()>();
        let second = tokio::task::spawn_blocking(move || {
            reached.send(()).expect("announce");
            let _ = second_released.recv();
        });
        release_first.send(()).expect("release the first");
        first.await.expect("first");
        reaching.await.expect("the second ran");
        assert!(
            is_locked(root.path()),
            "the acquire never took the directory lock"
        );
        acquire.abort();
        let _ = acquire.await;
        assert!(
            is_locked(root.path()),
            "the directory lock was released under the repair"
        );
        release_second.send(()).expect("release the second");
        second.await.expect("second");
        let deadline = Instant::now() + Duration::from_secs(10);
        while is_locked(root.path()) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            !is_locked(root.path()),
            "the directory lock was never released"
        );
    });
}
