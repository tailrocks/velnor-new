// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::{MetadataExt, symlink};

use super::super::testing::Scratch;
use super::*;

fn accepted() -> AcceptedConfig {
    AcceptedConfig {
        config: "[tools]\n".to_owned(),
        lock: String::new(),
        rust_toolchain: None,
    }
}

#[tokio::test]
async fn create_makes_a_root_only_its_owner_can_enter() {
    let scratch = Scratch::new("isolation-mode");
    let temp = scratch.0.join("temp");
    std::fs::create_dir_all(&temp).unwrap_or_else(|error| panic!("{error}"));

    let isolation = Isolation::create(&temp, &scratch.0, &accepted())
        .await
        .unwrap_or_else(|error| panic!("{error}"));

    let root = isolation.config_dir();
    let stats = std::fs::metadata(root.parent().unwrap_or_else(|| panic!("no parent")))
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(stats.mode() & 0o777, 0o700);
}

#[test]
fn make_private_refuses_an_existing_link_and_directory() {
    let scratch = Scratch::new("isolation-link");
    let outside = scratch.0.join("outside");
    let linked = scratch.0.join("linked");
    std::fs::create_dir_all(&outside).unwrap_or_else(|error| panic!("{error}"));
    symlink(&outside, &linked).unwrap_or_else(|error| panic!("{error}"));

    assert!(make_private(&linked).is_err());
    assert!(make_private(&outside).is_err());
}
