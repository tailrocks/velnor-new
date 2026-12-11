// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{File, TryLockError};
use std::os::unix::fs::MetadataExt;
use std::os::unix::fs::symlink;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::{Held, open_entry, repair_entry};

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

#[tokio::test]
async fn repair_waits_for_exclusive_access_to_the_directory() {
    let root = Scratch::new("excluded");
    let path = root.path().join("mirror.lock");
    std::fs::create_dir(&path).expect("create invalid lock directory");
    let directory = File::open(root.path()).expect("open parent directory");
    directory.lock().expect("lock parent directory");
    let (started, starting) = tokio::sync::oneshot::channel();
    let mut caller = tokio::spawn({
        let path = path.clone();
        async move {
            started.send(()).expect("announce caller start");
            Held::acquire(&path).await
        }
    });
    starting.await.expect("caller started");
    assert!(
        tokio::time::timeout(Duration::from_secs(1), &mut caller)
            .await
            .is_err(),
        "acquisition finished while another caller controlled the directory"
    );
    assert!(path.is_dir(), "repair changed an excluded entry");
    drop(directory);
    let held = tokio::time::timeout(Duration::from_secs(10), caller)
        .await
        .expect("repair completed after release")
        .expect("join caller")
        .expect("acquire repaired lock");
    let published = std::fs::symlink_metadata(&path).expect("inspect published entry");
    assert!(published.is_file());
    assert_eq!(
        held.file().metadata().expect("inspect held entry").ino(),
        published.ino()
    );
    assert!(is_locked(&path));
}

#[test]
fn an_in_flight_repair_keeps_the_directory_locked_through_shutdown() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime");
    let root = Scratch::new("shutdown");
    let path = root.path().join("mirror.lock");
    std::fs::create_dir(&path).expect("create invalid lock directory");
    let (started, starting) = tokio::sync::oneshot::channel();
    let (release, releasing) = mpsc::channel::<()>();
    let (repaired, repairing) = mpsc::channel::<()>();
    runtime.block_on(async {
        let _caller = tokio::spawn(repair_entry(path.clone(), move |path| {
            started.send(()).expect("announce repair start");
            releasing.recv().expect("receive repair release");
            let file = open_entry(path)?;
            repaired.send(()).expect("announce repair completion");
            Ok(file)
        }));
        tokio::time::timeout(Duration::from_secs(10), starting)
            .await
            .expect("repair started")
            .expect("receive repair start");
        assert!(is_locked(root.path()), "repair never acquired the guard");
    });
    runtime.shutdown_background();
    assert!(is_locked(root.path()), "shutdown released the repair guard");
    release.send(()).expect("release repair");
    repairing
        .recv_timeout(Duration::from_secs(10))
        .expect("repair completes after shutdown");
    assert!(is_regular_file(&path));
    let next = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build second runtime");
    let _held = next.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), Held::acquire(&path))
            .await
            .expect("repair guard released")
            .expect("acquire after shutdown")
    });
    assert!(is_locked(&path));
}
