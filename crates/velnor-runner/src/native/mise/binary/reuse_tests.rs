// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::fd::OwnedFd;

use super::super::testing::Scratch;
use super::nofollow::create_below;
use super::*;

fn inode(descriptor: &OwnedFd) -> u64 {
    rustix::fs::fstat(descriptor)
        .unwrap_or_else(|error| panic!("{error}"))
        .st_ino
}

#[tokio::test]
async fn create_below_reuses_an_existing_real_tree() {
    let scratch = Scratch::new("reuse-tree");
    let home = scratch.0.join("home");
    let leaf = home.join(".cargo/registry");
    std::fs::create_dir_all(&home).unwrap_or_else(|error| panic!("{error}"));

    let first = create_below(&home, &leaf, Mode::from_raw_mode(0o755)).await;
    std::fs::write(leaf.join("marker"), "kept").unwrap_or_else(|error| panic!("{error}"));
    let second = create_below(&home, &leaf, Mode::from_raw_mode(0o755)).await;

    let (first, second) = (
        first.unwrap_or_else(|error| panic!("{error}")),
        second.unwrap_or_else(|error| panic!("{error}")),
    );
    assert_eq!(inode(&first), inode(&second));
    assert_eq!(
        scratch.entries("home/.cargo/registry"),
        vec!["marker".to_owned()]
    );
}
