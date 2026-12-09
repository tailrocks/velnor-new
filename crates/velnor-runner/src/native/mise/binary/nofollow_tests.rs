// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::{PermissionsExt, symlink};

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

#[tokio::test]
async fn fetch_verified_refuses_a_linked_install_directory_holding_the_pinned_binary() {
    let scratch = Scratch::new("linked-install-dir-pinned");
    let server = super::super::testing::Server::serving(BODY.to_vec()).await;
    plant(&scratch, ".local/share/velnor");
    let pinned = scratch.0.join("outside").join("mise").join(VERSION);
    std::fs::create_dir_all(&pinned).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(pinned.join(BINARY), BODY).unwrap_or_else(|error| panic!("{error}"));
    std::fs::set_permissions(pinned.join(BINARY), std::fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|error| panic!("{error}"));
    let home = scratch.0.join("home");
    let destination = home
        .join(".local/share/velnor/mise")
        .join(VERSION)
        .join(BINARY);

    let result = fetch(&server, &digest_of(BODY), &home, &destination).await;

    assert!(invalid(result).contains(".local/share/velnor"));
    assert_eq!(server.requests(), Vec::<String>::new());
}

#[tokio::test]
async fn fetch_verified_never_writes_outside_after_the_directory_is_swapped() {
    let scratch = Scratch::new("swap-after-walk");
    let home = scratch.0.join("home");
    let version_dir = home.join(".local/share/velnor/mise").join(VERSION);
    std::fs::create_dir_all(&home).unwrap_or_else(|error| panic!("{error}"));
    let outside = scratch.0.join("outside");
    std::fs::create_dir_all(&outside).unwrap_or_else(|error| panic!("{error}"));
    let (moved, swapped, target) = (
        scratch.0.join("moved"),
        version_dir.clone(),
        outside.clone(),
    );
    let server = super::super::testing::Server::start(move |_| {
        std::fs::rename(&swapped, &moved).unwrap_or_else(|error| panic!("{error}"));
        symlink(&target, &swapped).unwrap_or_else(|error| panic!("{error}"));
        super::super::testing::Reply::Body(BODY.to_vec())
    })
    .await;

    let result = fetch(&server, &digest_of(BODY), &home, &version_dir.join(BINARY)).await;

    assert!(matches!(result, Ok(Fetched::Done)), "{result:?}");
    assert_eq!(scratch.entries("outside"), Vec::<String>::new());
    assert_eq!(scratch.entries("moved"), vec![BINARY.to_owned()]);
}
