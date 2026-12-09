// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::{PermissionsExt, symlink};

use super::super::testing::{Reply, Scratch, Server};
use super::tests::{PATH, VERSION, digest_of, fetch, invalid};
use super::*;

const BODY: &[u8] = b"#!/bin/sh\necho verified\n";

#[tokio::test]
async fn fetch_verified_refuses_a_plain_http_url() {
    let scratch = Scratch::new("plain-http");
    let server = Server::serving(BODY.to_vec()).await;
    let destination = scratch.0.join("a/b/mise");

    let result = fetch_verified(
        VERSION,
        &server.url(PATH),
        &digest_of(BODY),
        false,
        &destination,
        None,
    )
    .await;

    assert!(invalid(result).contains("download failed"));
    assert_eq!(server.requests(), Vec::<String>::new());
    assert_eq!(scratch.entries("a/b"), Vec::<String>::new());
}

#[tokio::test]
async fn fetch_verified_gives_up_on_an_endless_redirect() {
    let scratch = Scratch::new("redirect-loop");
    let server = Server::start(|_| Reply::Redirect("/again".to_owned())).await;
    let destination = scratch.0.join("a/b/mise");

    let result = fetch(&server, &digest_of(BODY), &destination).await;

    assert!(invalid(result).contains("download failed"));
    assert!(server.requests().len() <= 6, "{:?}", server.requests());
    assert_eq!(scratch.entries("a/b"), Vec::<String>::new());
}

#[tokio::test]
async fn fetch_verified_follows_a_single_redirect() {
    let scratch = Scratch::new("redirect-once");
    let server = Server::start(|path| {
        if path == PATH {
            Reply::Redirect("/final".to_owned())
        } else {
            Reply::Body(BODY.to_vec())
        }
    })
    .await;
    let destination = scratch.0.join("a/b/mise");

    let result = fetch(&server, &digest_of(BODY), &destination).await;

    assert!(matches!(result, Ok(Fetched::Done)), "{result:?}");
    assert_eq!(std::fs::read(&destination).ok(), Some(BODY.to_vec()));
    assert_eq!(server.requests().len(), 2);
}

#[tokio::test]
async fn fetch_verified_replaces_a_planted_destination() {
    let scratch = Scratch::new("planted");
    let server = Server::serving(BODY.to_vec()).await;
    let destination = scratch.0.join("a/b/mise");
    std::fs::create_dir_all(scratch.0.join("a/b")).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(&destination, "planted").unwrap_or_else(|error| panic!("{error}"));
    std::fs::set_permissions(&destination, std::fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|error| panic!("{error}"));

    let result = fetch(&server, &digest_of(BODY), &destination).await;

    assert!(matches!(result, Ok(Fetched::Done)), "{result:?}");
    assert_eq!(std::fs::read(&destination).ok(), Some(BODY.to_vec()));
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn fetch_verified_replaces_a_fifo_destination() {
    let scratch = Scratch::new("fifo-destination");
    let server = Server::serving(BODY.to_vec()).await;
    let destination = scratch.0.join("a/b/mise");
    std::fs::create_dir_all(scratch.0.join("a/b")).unwrap_or_else(|error| panic!("{error}"));
    let made = std::process::Command::new("mkfifo")
        .arg(&destination)
        .status()
        .unwrap_or_else(|error| panic!("run mkfifo: {error}"));
    assert!(made.success());

    let result = fetch(&server, &digest_of(BODY), &destination).await;

    assert!(matches!(result, Ok(Fetched::Done)), "{result:?}");
    assert_eq!(std::fs::read(&destination).ok(), Some(BODY.to_vec()));
}

#[tokio::test]
async fn fetch_verified_replaces_a_linked_destination_without_following_it() {
    let scratch = Scratch::new("linked-destination");
    let server = Server::serving(BODY.to_vec()).await;
    let destination = scratch.0.join("a/b/mise");
    let target = scratch.0.join("target");
    std::fs::create_dir_all(scratch.0.join("a/b")).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(&target, BODY).unwrap_or_else(|error| panic!("{error}"));
    symlink(&target, &destination).unwrap_or_else(|error| panic!("{error}"));

    let result = fetch(&server, &digest_of(BODY), &destination).await;

    assert!(matches!(result, Ok(Fetched::Done)), "{result:?}");
    let stats = std::fs::symlink_metadata(&destination).unwrap_or_else(|error| panic!("{error}"));
    assert!(stats.is_file(), "the link was followed");
    assert_eq!(server.requests().len(), 1);
    assert_eq!(std::fs::read(&target).ok(), Some(BODY.to_vec()));
}

#[tokio::test]
async fn fetch_verified_leaves_nothing_after_an_http_error() {
    let scratch = Scratch::new("http-error");
    let server = Server::start(|_| Reply::Status(404)).await;
    let destination = scratch.0.join("a/b/mise");

    let result = fetch(&server, &digest_of(BODY), &destination).await;

    assert!(invalid(result).contains("download failed"));
    assert_eq!(scratch.entries("a/b"), Vec::<String>::new());
}

#[tokio::test]
async fn fetch_verified_leaves_nothing_after_a_truncated_body() {
    let scratch = Scratch::new("truncated");
    let server = Server::start(|_| Reply::Short {
        announced: 1000,
        body: b"short".to_vec(),
    })
    .await;
    let destination = scratch.0.join("a/b/mise");

    let result = fetch(&server, &digest_of(BODY), &destination).await;

    assert!(invalid(result).contains("download failed"));
    assert!(!destination.exists());
    assert_eq!(scratch.entries("a/b"), Vec::<String>::new());
}

#[tokio::test]
async fn fetch_verified_replaces_a_matching_destination_that_is_not_mode_0755() {
    for mode in [0o644, 0o4777] {
        let scratch = Scratch::new("mode");
        let server = Server::serving(BODY.to_vec()).await;
        let destination = scratch.0.join("a/b/mise");
        std::fs::create_dir_all(scratch.0.join("a/b")).unwrap_or_else(|error| panic!("{error}"));
        std::fs::write(&destination, BODY).unwrap_or_else(|error| panic!("{error}"));
        std::fs::set_permissions(&destination, std::fs::Permissions::from_mode(mode))
            .unwrap_or_else(|error| panic!("{error}"));

        let result = fetch(&server, &digest_of(BODY), &destination).await;

        assert!(matches!(result, Ok(Fetched::Done)), "{mode:o} {result:?}");
        let actual =
            std::fs::metadata(&destination).map(|stats| stats.permissions().mode() & 0o7777);
        assert_eq!(actual.ok(), Some(0o755), "{mode:o}");
    }
}

#[tokio::test]
async fn fetch_verified_sweeps_partial_downloads_a_killed_job_left_behind() {
    let scratch = Scratch::new("stale");
    let server = Server::serving(BODY.to_vec()).await;
    let destination = scratch.0.join("a/b/mise");
    std::fs::create_dir_all(scratch.0.join("a/b")).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(scratch.0.join("a/b/.mise-download-dead"), b"half")
        .unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(scratch.0.join("a/b/keep"), b"other").unwrap_or_else(|error| panic!("{error}"));

    let result = fetch(&server, &digest_of(BODY), &destination).await;

    assert!(matches!(result, Ok(Fetched::Done)), "{result:?}");
    assert_eq!(scratch.entries("a/b"), ["keep", "mise"]);
}
