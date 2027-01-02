// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write as _;

use anyhow::{Context as _, Result};
use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest as _, Sha256};

use super::super::proto::{Denied, Request, Response};
use super::super::tests::{Fixture, facts_named};
use super::super::{BrokerClient, StoreWriter};
use super::{bounded, serving};
use crate::broker::cache::cache_owner_hash;
use crate::broker::tools_index::{INDEX_DIR, derive_tools_key};

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn archive(script: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    {
        let mut builder = tar::Builder::new(&mut encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(u64::try_from(script.len())?);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, "velnor-ci", script)?;
        builder.finish()?;
    }
    Ok(encoder.finish()?)
}

async fn client_for(fixture: &Fixture) -> Result<BrokerClient> {
    let (socket, _server) = serving(fixture)?;
    Ok(bounded("the broker hello", BrokerClient::connect(socket)).await?)
}

async fn publish_archive(store: &StoreWriter, bytes: &[u8], content: &str) -> Result<()> {
    let path = std::env::temp_dir().join(format!("velnor-tool-{}", uuid::Uuid::new_v4()));
    std::fs::write(&path, bytes)?;
    let file = std::fs::File::open(&path)?;
    let archive_sha = hex(&Sha256::digest(bytes));
    let result = store.publish_tool(&archive_sha, content, &file).await;
    let _ = std::fs::remove_file(&path);
    result.map_err(|message| anyhow::anyhow!(message))
}

#[tokio::test]
async fn remote_tool_upload_binds_the_archive_and_binary_digests() -> Result<()> {
    let fixture = Fixture::new()?;
    let store = StoreWriter::Remote(client_for(&fixture).await?);
    let script = b"#!/bin/sh\necho velnor-ci\n";
    let bytes = archive(script)?;
    let archive_sha = hex(&Sha256::digest(&bytes));
    let binary_sha = hex(&Sha256::digest(script));
    publish_archive(&store, &bytes, &binary_sha)
        .await
        .context("publish the valid tool")?;
    let published = fixture.root().join("tools/velnor-ci").join(&archive_sha);
    assert_eq!(std::fs::read(published.join("velnor-ci"))?, script);
    assert_eq!(
        std::fs::read_to_string(published.join(".ready"))?,
        binary_sha
    );
    assert_eq!(
        std::fs::read_to_string(published.join("archive.sha256"))?,
        format!("{archive_sha}\n")
    );

    let other = archive(b"#!/bin/sh\necho other\n")?;
    let error = publish_archive(&store, &other, &binary_sha)
        .await
        .expect_err("the binary digest mismatch was accepted");
    assert!(error.to_string().contains("not the declared"), "{error}");
    let other_sha = hex(&Sha256::digest(&other));
    assert!(
        !fixture
            .root()
            .join("tools/velnor-ci")
            .join(&other_sha)
            .exists()
    );
    let wrong_archive = "1".repeat(64);
    let error = publish_archive(&store, &other, &wrong_archive)
        .await
        .expect_err("the archive digest mismatch was accepted");
    assert!(error.to_string().contains("not the declared"), "{error}");
    assert!(
        !fixture
            .root()
            .join("tools/velnor-ci")
            .join(&wrong_archive)
            .exists()
    );
    Ok(())
}

#[tokio::test]
async fn remote_tool_upload_is_denied_for_untrusted_events() -> Result<()> {
    let fork = Fixture::with(
        r#"{"kind": "pull_request", "number": 7, "base_branch": "main", "head": "fork"}"#,
        |broker| broker,
    )?;
    let store = StoreWriter::Remote(client_for(&fork).await?);
    let error = publish_archive(&store, &archive(b"#!/bin/sh\n")?, &"a".repeat(64))
        .await
        .expect_err("a fork uploaded a tool");
    assert!(error.to_string().contains("fork pull request"), "{error}");
    let same = Fixture::from_facts(
        facts_named(
            "pull_request",
            r#"{"kind": "pull_request", "number": 7, "base_branch": "main", "head": "same_repository"}"#,
        )?,
        |broker| broker,
    )?;
    let store = StoreWriter::Remote(client_for(&same).await?);
    let error = publish_archive(&store, &archive(b"#!/bin/sh\n")?, &"a".repeat(64))
        .await
        .expect_err("a pull request uploaded a shared tool");
    assert!(
        error.to_string().contains("event without write access"),
        "{error}"
    );
    let feature = Fixture::with(r#"{"kind": "branch", "branch": "feature"}"#, |broker| {
        broker
    })?;
    let store = StoreWriter::Remote(client_for(&feature).await?);
    let error = publish_archive(&store, &archive(b"#!/bin/sh\n")?, &"a".repeat(64))
        .await
        .expect_err("a feature branch uploaded a shared tool");
    assert!(
        error.to_string().contains("event without write access"),
        "{error}"
    );
    Ok(())
}

const MISE_VERSION: &str = "2026.11.10";
const TRUSTED_CONFIG: &str = "[settings]\nlockfile = true\n";
const TRUSTED_LOCK: &str = "[tools]\n";
const TRUSTED_RUST_TOOLCHAIN: &str = "[toolchain]\nchannel = \"1.90.0\"\n";

fn tools_request(store_key: &str, activation: &str, root: &std::path::Path) -> Result<Request> {
    std::fs::create_dir_all(root.join("tools").join(store_key).join("data/bin"))?;
    std::fs::create_dir_all(root.join("tools").join(store_key).join("rustup"))?;
    std::fs::create_dir_all(root.join(format!("tools/mise/{MISE_VERSION}/tool-bin")))?;
    let tools = std::fs::canonicalize(root.join("tools"))?;
    let bin_dir = tools.join(store_key).join("data/bin");
    let rustup = tools.join(store_key).join("rustup");
    let mise = tools.join("mise").join(MISE_VERSION);
    let mbx = mise.join("mbx");
    std::fs::write(&mbx, b"#!/bin/sh\n")?;
    std::fs::set_permissions(&mbx, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    Ok(Request::PublishToolsIndex {
        tools_key: derive_tools_key(store_key, activation),
        store_key: store_key.to_owned(),
        activation_digest: activation.to_owned(),
        mise_version: MISE_VERSION.to_owned(),
        bin_dirs: vec![
            bin_dir.to_string_lossy().into_owned(),
            mise.join("tool-bin").to_string_lossy().into_owned(),
        ],
        env_exports: vec![
            (
                "RUSTUP_HOME".to_owned(),
                rustup.to_string_lossy().into_owned(),
            ),
            ("RUSTUP_TOOLCHAIN".to_owned(), "stable".to_owned()),
        ],
        tool_versions: vec![("node".to_owned(), "26.13.1".to_owned())],
        mbx_cargo_shim_target: Some(mbx.to_string_lossy().into_owned()),
    })
}

#[tokio::test]
async fn remote_publish_tools_index_round_trips_and_validates() -> Result<()> {
    let upstream = super::upstream::Upstream::new()?;
    let fixture = Fixture::from_facts(upstream.facts()?, |broker| broker)?;
    let client = client_for(&fixture).await?;
    let fetched = bounded(
        "the fetch",
        client.call(Request::FetchMirror {
            token: None,
            all_refs: false,
        }),
    )
    .await?;
    assert_eq!(
        fetched.response,
        Response::Done {
            notices: Vec::new()
        }
    );
    let (store_key, activation) = crate::native::test_tools_identity(
        MISE_VERSION,
        TRUSTED_CONFIG,
        Some(TRUSTED_LOCK),
        Some(TRUSTED_RUST_TOOLCHAIN),
    );
    let request = tools_request(&store_key, &activation, &fixture.root())?;
    let tools_key = derive_tools_key(&store_key, &activation);
    let owner = cache_owner_hash(&fixture.facts);
    let reply = bounded("the index publish", client.call(request.clone())).await?;
    assert_eq!(
        reply.response,
        Response::Published {
            scope: format!("tools/{INDEX_DIR}/{owner}/{tools_key}")
        }
    );
    let directory = fixture
        .root()
        .join("tools")
        .join(INDEX_DIR)
        .join(&owner)
        .join(&tools_key);
    assert!(directory.join(".velnor-tools-index.bin").is_file());
    assert!(directory.join(".ready").is_file());
    let again = bounded("the repeat publish", client.call(request.clone())).await?;
    assert_eq!(again.response, Response::AlreadyExists);
    index_trusted_commit_refusals(&client, &request, &store_key).await?;
    index_record_refusals(&client, &request, &fixture, &store_key).await?;
    index_event_refusals(&request).await
}

async fn index_record_refusals(
    client: &BrokerClient,
    request: &Request,
    fixture: &Fixture,
    store_key: &str,
) -> Result<()> {
    let mut escaped = request.clone();
    if let Request::PublishToolsIndex { tools_key, .. } = &mut escaped {
        *tools_key = "c".repeat(64);
    }
    let reply = bounded("the mismatched key", client.call(escaped)).await?;
    assert!(
        matches!(&reply.response, Response::Failed { message } if message.contains("does not match its store key")),
        "{:?}",
        reply.response
    );
    let tools = std::fs::canonicalize(fixture.root().join("tools"))?;
    let mut lexical = request.clone();
    if let Request::PublishToolsIndex { bin_dirs, .. } = &mut lexical {
        *bin_dirs = vec![format!("{}/../cache", tools.display())];
    }
    let reply = bounded("the lexical escape", client.call(lexical)).await?;
    assert!(
        matches!(&reply.response, Response::Failed { message } if message.contains("outside the read-only tools store")),
        "{:?}",
        reply.response
    );
    let outside = fixture.root().join("outside");
    std::fs::create_dir_all(&outside)?;
    let link = tools.join(store_key).join("data/link");
    std::os::unix::fs::symlink(&outside, &link)?;
    let mut linked = request.clone();
    if let Request::PublishToolsIndex { bin_dirs, .. } = &mut linked {
        *bin_dirs = vec![link.to_string_lossy().into_owned()];
    }
    let reply = bounded("the linked escape", client.call(linked)).await?;
    assert!(
        matches!(&reply.response, Response::Failed { message } if message.contains("outside the read-only tools store")),
        "{:?}",
        reply.response
    );
    let mut bad_env = request.clone();
    if let Request::PublishToolsIndex { env_exports, .. } = &mut bad_env {
        *env_exports = vec![("PATH".to_owned(), "/tmp".to_owned())];
    }
    let reply = bounded("the bad env export", client.call(bad_env)).await?;
    assert!(
        matches!(&reply.response, Response::Failed { message } if message.contains("outside the read-only tools store")),
        "{:?}",
        reply.response
    );
    let mut bad_tools = request.clone();
    if let Request::PublishToolsIndex { tool_versions, .. } = &mut bad_tools {
        *tool_versions = vec![("bad-name".to_owned(), "26.13.1".to_owned())];
    }
    let reply = bounded("the bad tool version", client.call(bad_tools)).await?;
    assert!(matches!(reply.response, Response::Failed { .. }));
    Ok(())
}

async fn index_trusted_commit_refusals(
    client: &BrokerClient,
    request: &Request,
    store_key: &str,
) -> Result<()> {
    let mut version = request.clone();
    if let Request::PublishToolsIndex { mise_version, .. } = &mut version {
        *mise_version = "2026.11.11".to_owned();
    }
    let reply = bounded("the wrong mise version", client.call(version)).await?;
    assert!(
        matches!(&reply.response, Response::Failed { message } if message.contains("does not match the trusted commit")),
        "{:?}",
        reply.response
    );
    let wrong_activation = "c".repeat(64);
    let mut activation = request.clone();
    if let Request::PublishToolsIndex {
        tools_key,
        activation_digest,
        ..
    } = &mut activation
    {
        *activation_digest = wrong_activation.clone();
        *tools_key = derive_tools_key(store_key, &wrong_activation);
    }
    let reply = bounded("the wrong activation", client.call(activation)).await?;
    assert!(
        matches!(&reply.response, Response::Failed { message } if message.contains("does not match the trusted commit")),
        "{:?}",
        reply.response
    );
    Ok(())
}

async fn index_event_refusals(request: &Request) -> Result<()> {
    let same = Fixture::from_facts(
        facts_named(
            "pull_request",
            r#"{"kind": "pull_request", "number": 7, "base_branch": "main", "head": "same_repository"}"#,
        )?,
        |broker| broker,
    )?;
    let same_client = client_for(&same).await?;
    let reply = bounded("the untrusted publish", same_client.call(request.clone())).await?;
    assert_eq!(reply.response, Response::Denied(Denied::ReadOnlyEvent));
    let fork = Fixture::with(
        r#"{"kind": "pull_request", "number": 7, "base_branch": "main", "head": "fork"}"#,
        |broker| broker,
    )?;
    let fork_client = client_for(&fork).await?;
    let reply = bounded("the fork publish", fork_client.call(request.clone())).await?;
    assert_eq!(reply.response, Response::Denied(Denied::ForkPullRequest));
    let feature = Fixture::with(r#"{"kind": "branch", "branch": "feature"}"#, |broker| {
        broker
    })?;
    let feature_client = client_for(&feature).await?;
    let reply = bounded(
        "the feature branch publish",
        feature_client.call(request.clone()),
    )
    .await?;
    assert_eq!(reply.response, Response::Denied(Denied::ReadOnlyEvent));
    Ok(())
}
