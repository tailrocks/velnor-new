// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;

use super::super::testing::Scratch;
use super::nofollow::create_below;
use super::tests::{VERSION, digest_of, fetch, invalid};
use super::*;

const BODY: &[u8] = b"#!/bin/sh\necho verified\n";

fn plant(scratch: &Scratch, link: &str) {
    let outside = scratch.0.join("outside");
    let linked = scratch.0.join("home").join(link);
    std::fs::create_dir_all(&outside).unwrap_or_else(|error| panic!("{error}"));
    std::fs::create_dir_all(linked.parent().unwrap_or_else(|| panic!("no parent")))
        .unwrap_or_else(|error| panic!("{error}"));
    symlink(&outside, &linked).unwrap_or_else(|error| panic!("{error}"));
}

#[tokio::test]
async fn fetch_verified_refuses_a_linked_install_directory() {
    let scratch = Scratch::new("linked-install-dir");
    let server = super::super::testing::Server::serving(BODY.to_vec()).await;
    plant(&scratch, ".local/share/velnor");
    let home = scratch.0.join("home");
    let destination = home
        .join(".local/share/velnor/mise")
        .join(VERSION)
        .join(BINARY);

    let result = fetch(&server, &digest_of(BODY), &home, &destination).await;

    assert!(invalid(result).contains(".local/share/velnor"));
    assert_eq!(scratch.entries("outside"), Vec::<String>::new());
    assert_eq!(server.requests(), Vec::<String>::new());
}

#[tokio::test]
async fn create_below_refuses_a_linked_final_component() {
    let scratch = Scratch::new("linked-final");
    plant(&scratch, ".cargo");
    let home = scratch.0.join("home");

    let result = create_below(&home, &home.join(".cargo"), Mode::from_raw_mode(0o755)).await;

    assert!(matches!(result, Err(ExecError::Invalid(_))), "{result:?}");
    assert_eq!(scratch.entries("outside"), Vec::<String>::new());
}
