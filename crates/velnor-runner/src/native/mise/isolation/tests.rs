// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;

use super::super::testing::Scratch;
use super::*;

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
