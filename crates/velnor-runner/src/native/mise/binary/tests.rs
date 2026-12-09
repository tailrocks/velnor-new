// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use super::super::testing::{Reply, Scratch, Server};
use super::*;

pub(super) const VERSION: &str = "2026.11.10";
pub(super) const PATH: &str = "/v2026.11.10/mise";

pub(super) fn digest_of(bytes: &[u8]) -> String {
    hex_digest(digest::digest(&digest::SHA256, bytes).as_ref())
}

pub(super) fn invalid(result: Result<Fetched, ExecError>) -> String {
    match result {
        Err(ExecError::Invalid(message)) => message,
        other => panic!("expected ExecError::Invalid, got {other:?}"),
    }
}

pub(super) async fn fetch(
    server: &Server,
    expected: &str,
    home: &Path,
    destination: &Path,
) -> Result<Fetched, ExecError> {
    fetch_verified(
        VERSION,
        &Verified {
            url: server.url(PATH),
            expected: expected.to_string(),
        },
        true,
        home,
        destination,
        None,
        &mut |_| {},
    )
    .await
}

#[tokio::test]
async fn fetch_verified_installs_a_matching_download() {
    let scratch = Scratch::new("install");
    let body = b"#!/bin/sh\necho mise\n".to_vec();
    let server = Server::serving(body.clone()).await;
    let destination = scratch.0.join("a/b/mise");

    let first = fetch(&server, &digest_of(&body), &scratch.0, &destination).await;
    let second = fetch(&server, &digest_of(&body), &scratch.0, &destination).await;

    assert!(matches!(first, Ok(Fetched::Done)), "{first:?}");
    assert!(matches!(second, Ok(Fetched::Done)), "{second:?}");
    assert_eq!(std::fs::read(&destination).ok(), Some(body));
    let mode = std::fs::metadata(&destination).map(|stats| stats.permissions().mode() & 0o777);
    assert_eq!(mode.ok(), Some(0o755));
    assert_eq!(scratch.entries("a/b"), ["mise"]);
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn fetch_verified_refuses_a_mismatch_and_leaves_nothing() {
    let scratch = Scratch::new("mismatch");
    let server = Server::serving(b"served".to_vec()).await;
    let destination = scratch.0.join("a/b/mise");

    let result = fetch(&server, &digest_of(b"expected"), &scratch.0, &destination).await;

    assert_eq!(invalid(result), "mise 2026.11.10 sha256 mismatch");
    assert!(!destination.exists());
    assert_eq!(scratch.entries("a/b"), Vec::<String>::new());
}

#[tokio::test]
async fn fetch_verified_refuses_an_oversized_body() {
    let scratch = Scratch::new("oversized");
    let server = Server::start(|_| Reply::Zeros(268_435_457)).await;
    let destination = scratch.0.join("a/b/mise");

    let result = fetch(&server, &digest_of(b"any"), &scratch.0, &destination).await;

    assert_eq!(invalid(result), "mise 2026.11.10 download exceeds 256 MiB");
    assert!(!destination.exists());
    assert_eq!(scratch.entries("a/b"), Vec::<String>::new());
}

#[tokio::test]
async fn fetch_verified_stops_when_cancelled_and_leaves_nothing() {
    let scratch = Scratch::new("cancelled");
    let server = Server::start(|_| Reply::Stall {
        announced: 1 << 20,
        partial: vec![0; 4096],
    })
    .await;
    let destination = scratch.0.join("a/b/mise");
    let cancel = JobCancel::new();
    let url = server.url(PATH);
    let expected = digest_of(b"any");
    let verified = Verified {
        url: url.clone(),
        expected: expected.clone(),
    };
    let mut ignore = |_: &Path| {};
    let fetching = fetch_verified(
        VERSION,
        &verified,
        true,
        &scratch.0,
        &destination,
        Some(&cancel),
        &mut ignore,
    );
    let watcher = async {
        while !scratch
            .entries("a/b")
            .iter()
            .any(|name| name.starts_with(".mise-download-"))
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        cancel.cancel();
    };

    let result = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(fetching, watcher).0
    })
    .await;

    assert!(matches!(result, Ok(Ok(Fetched::Cancelled))), "{result:?}");
    assert!(!destination.exists());
    assert_eq!(scratch.entries("a/b"), Vec::<String>::new());
}

#[test]
fn pinned_source_maps_the_four_table_platforms() {
    let row = velnor_model::mise_binary("2026.11.10")
        .unwrap_or_else(|error| panic!("the pinned row: {error}"));
    let digest = |key: &str| {
        row.sha256
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, digest)| *digest)
    };
    let mut seen = Vec::new();
    for (os, arch, suffix, key) in [
        ("linux", "aarch64", "linux-arm64", "Linux-ARM64"),
        ("linux", "x86_64", "linux-x64", "Linux-X64"),
        ("macos", "aarch64", "macos-arm64", "macOS-ARM64"),
        ("macos", "x86_64", "macos-x64", "macOS-X64"),
    ] {
        let pinned = pinned_source("2026.11.10", os, arch)
            .unwrap_or_else(|error| panic!("{os}-{arch}: {error}"));
        assert_eq!(
            pinned.url,
            format!(
                "https://github.com/jdx/mise/releases/download/v2026.11.10/mise-v2026.11.10-{suffix}"
            )
        );
        assert_eq!(Some(pinned.sha256), digest(key));
        seen.push(pinned.sha256);
    }
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 4);
}

#[test]
fn pinned_source_refuses_an_unpinned_version_and_platform() {
    let version = pinned_source("2026.11.9", "linux", "aarch64");
    let windows = pinned_source("2026.11.10", "windows", "x86_64");
    let riscv = pinned_source("2026.11.10", "linux", "riscv64");

    assert!(invalid_source(version).contains("MISE_BINARIES"));
    assert_eq!(
        invalid_source(windows),
        "mise policy: no pinned mise binary for windows-x86_64"
    );
    assert_eq!(
        invalid_source(riscv),
        "mise policy: no pinned mise binary for linux-riscv64"
    );
}

fn invalid_source(result: Result<PinnedSource, ExecError>) -> String {
    match result {
        Err(ExecError::Invalid(message)) => message,
        other => panic!("expected ExecError::Invalid, got {other:?}"),
    }
}
