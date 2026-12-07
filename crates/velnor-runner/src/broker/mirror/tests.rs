// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::time::SystemTime;

use super::held::Held;

struct Root(PathBuf);

impl Root {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "velnor-mirror-root-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir(&path).expect("create temporary root");
        Self(path)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn lock_path(mirror: &std::path::Path) -> PathBuf {
    let mut path = mirror.as_os_str().to_owned();
    path.push(".lock");
    path.into()
}

async fn assert_prepared(mirror: &std::path::Path) {
    let metadata = tokio::fs::symlink_metadata(mirror)
        .await
        .expect("mirror metadata");
    assert!(metadata.is_dir());
    assert!(!metadata.file_type().is_symlink());
    for name in ["config", "objects", "refs"] {
        assert!(
            tokio::fs::symlink_metadata(mirror.join(name)).await.is_ok(),
            "{name}"
        );
    }
}

#[tokio::test]
async fn a_symlinked_mirror_root_is_replaced_and_its_target_is_left_alone() {
    let root = Root::new();
    let mirror = root.0.join("mirror");
    let target = root.0.join("target");
    std::fs::create_dir(&target).expect("create target");
    let unrelated = target.join("outside-allowlist");
    std::fs::write(&unrelated, "keep").expect("write unrelated file");
    symlink(&target, &mirror).expect("symlink mirror root");
    let held = Held::acquire(&lock_path(&mirror))
        .await
        .expect("lock mirror");

    super::prepare(&mirror, &held, SystemTime::now())
        .await
        .expect("prepare mirror");

    assert!(unrelated.is_file());
    assert_prepared(&mirror).await;
}

#[tokio::test]
async fn a_mirror_root_that_is_a_regular_file_is_replaced_by_a_directory() {
    let root = Root::new();
    let mirror = root.0.join("mirror");
    std::fs::write(&mirror, "not a directory").expect("write mirror file");
    let held = Held::acquire(&lock_path(&mirror))
        .await
        .expect("lock mirror");

    super::prepare(&mirror, &held, SystemTime::now())
        .await
        .expect("prepare mirror");

    assert_prepared(&mirror).await;
}
