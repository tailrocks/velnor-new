// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Command;

use anyhow::{Result, ensure};

use super::super::proto::{Denied, Request, Response};
use super::super::tests::{Fixture, Scratch, facts_named};
use super::super::{BrokerClient, mirror_path};
use super::upstream::Upstream;
use super::{bounded, serving};

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()?;
    ensure!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn checkout(upstream: &Upstream, dir: &Path) -> Result<()> {
    git(
        dir,
        &["clone", "-q", &upstream.bare().display().to_string(), "."],
    )?;
    git(dir, &["checkout", "-q", "--detach", &upstream.sha])?;
    for (key, value) in [
        ("core.ignorestat", "false"),
        ("core.trustctime", "true"),
        ("core.fsmonitor", "false"),
        ("gc.auto", "0"),
        ("maintenance.auto", "false"),
        ("fetch.writeCommitGraph", "false"),
    ] {
        git(dir, &["config", "--local", key, value])?;
    }
    Ok(())
}

async fn fixture_with_work(
    facts: super::super::TrustedFacts,
    workdir: &Path,
) -> Result<(Fixture, BrokerClient)> {
    let path = workdir.to_path_buf();
    let fixture = Fixture::from_facts(facts, move |broker| {
        broker.set_work_dir(path);
        broker
    })?;
    let (socket, _server) = serving(&fixture)?;
    let client = bounded("the broker hello", BrokerClient::connect(socket)).await?;
    Ok((fixture, client))
}

async fn seed_request(
    client: &BrokerClient,
    sha: &str,
    sparse: &str,
    path: &str,
) -> Result<Response> {
    Ok(bounded(
        "the seed publish",
        client.call(Request::PublishSeed {
            sha: sha.to_owned(),
            sparse: sparse.to_owned(),
            path: path.to_owned(),
            sparse_patterns: Vec::new(),
            cone: true,
        }),
    )
    .await?
    .response)
}

#[tokio::test]
async fn remote_publish_seed_accepts_a_checkout_and_rejects_bad_sources() -> Result<()> {
    let upstream = Upstream::new()?;
    let sha = upstream.sha.clone();
    let work = Scratch::new()?;
    let workdir = work.0.join("work");
    std::fs::create_dir_all(&workdir)?;
    let (fixture, client) = fixture_with_work(upstream.facts()?, &workdir).await?;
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
    let good = workdir.join("good");
    std::fs::create_dir_all(&good)?;
    checkout(&upstream, &good)?;
    git(
        &good,
        &["remote", "set-url", "origin", &fixture.facts.clone_url()],
    )?;
    let sparse = "b".repeat(64);
    let reply = seed_request(&client, &sha, &sparse, "good").await?;
    assert_eq!(
        reply,
        Response::Done {
            notices: Vec::new()
        }
    );
    let seed = fixture
        .root()
        .join("git-seeds")
        .join(super::super::seed::owner_hash_for(&fixture.facts))
        .join(&sha)
        .join(&sparse);
    assert_eq!(std::fs::read_to_string(seed.join(".git/HEAD"))?.trim(), sha);
    ensure!(
        std::fs::read_to_string(seed.join("file"))? == "x",
        "the seed does not hold the checkout"
    );
    let mirror = mirror_path(&fixture.root(), &fixture.facts)?;
    ensure!(mirror.is_dir(), "the mirror was not fetched");

    reject_bad_seed_sources(
        &upstream, &sha, &workdir, &work.0, &fixture, &client, &sparse,
    )
    .await?;
    Ok(())
}

async fn reject_bad_seed_sources(
    upstream: &Upstream,
    sha: &str,
    workdir: &Path,
    scratch: &Path,
    fixture: &Fixture,
    client: &BrokerClient,
    sparse: &str,
) -> Result<()> {
    let good = workdir.join("good");
    let tampered = workdir.join("tampered");
    std::fs::create_dir_all(&tampered)?;
    checkout(upstream, &tampered)?;
    git(
        &tampered,
        &["remote", "set-url", "origin", &fixture.facts.clone_url()],
    )?;
    std::fs::write(tampered.join("file"), "y")?;
    let bad_origin = workdir.join("bad-origin");
    std::fs::create_dir_all(&bad_origin)?;
    checkout(upstream, &bad_origin)?;
    git(
        &bad_origin,
        &["remote", "set-url", "origin", "file:///tmp/other.git"],
    )?;
    let origin_sparse = "d".repeat(64);
    let reply = seed_request(client, sha, &origin_sparse, "bad-origin").await?;
    ensure!(
        matches!(&reply, Response::Failed { message } if message.contains("could not be published")),
        "the bad origin was accepted: {reply:?}"
    );
    let other_sparse = "c".repeat(64);
    let reply = seed_request(client, sha, &other_sparse, "tampered").await?;
    assert!(
        matches!(&reply, Response::Failed { message } if message.contains("could not be published")),
        "{reply:?}"
    );
    ensure!(
        !fixture
            .root()
            .join("git-seeds")
            .join(super::super::seed::owner_hash_for(&fixture.facts))
            .join(sha)
            .join(&other_sparse)
            .exists(),
        "a tampered checkout was published as a seed"
    );

    let other = "d".repeat(40);
    std::fs::write(good.join(".git/HEAD"), format!("{other}\n"))?;
    let reply = seed_request(client, sha, sparse, "good").await?;
    assert!(
        matches!(&reply, Response::Failed { message } if message.contains("not a checkout of the commit")),
        "{reply:?}"
    );
    let absolute = seed_request(client, sha, sparse, "/etc").await?;
    assert!(
        matches!(&absolute, Response::Failed { message } if message.contains("not relative")),
        "{absolute:?}"
    );
    let parent = seed_request(client, sha, sparse, "../outside").await?;
    assert!(
        matches!(&parent, Response::Failed { message } if message.contains("not relative")),
        "{parent:?}"
    );
    let outside = scratch.join("outside");
    std::fs::create_dir_all(&outside)?;
    let escape = workdir.join("escape");
    std::os::unix::fs::symlink(&outside, &escape)?;
    let linked = seed_request(client, sha, sparse, "escape").await?;
    assert!(
        matches!(&linked, Response::Failed { message } if message.contains("outside the job work directory")),
        "{linked:?}"
    );
    let bad_key = seed_request(client, sha, "short", "good").await?;
    assert!(
        matches!(&bad_key, Response::Failed { message } if message.contains("seed key")),
        "{bad_key:?}"
    );
    Ok(())
}

#[tokio::test]
async fn remote_publish_seed_denies_untrusted_events_and_missing_workdir() -> Result<()> {
    let work = Scratch::new()?;
    let workdir = work.0.join("work");
    std::fs::create_dir_all(&workdir)?;
    let sha = "a".repeat(40);
    let sparse = "b".repeat(64);
    let same = Fixture::from_facts(
        facts_named(
            "pull_request",
            r#"{"kind": "pull_request", "number": 7, "base_branch": "main", "head": "same_repository"}"#,
        )?,
        |broker| {
            broker.set_work_dir(workdir.clone());
            broker
        },
    )?;
    let (socket, _server) = serving(&same)?;
    let client = bounded("the hello", BrokerClient::connect(socket)).await?;
    let reply = seed_request(&client, &sha, &sparse, "ws").await?;
    assert!(
        matches!(&reply, Response::Failed { message } if message.contains("does not exist")),
        "{reply:?}"
    );

    let fork = Fixture::with(
        r#"{"kind": "pull_request", "number": 7, "base_branch": "main", "head": "fork"}"#,
        |broker| broker,
    )?;
    let (socket, _server) = serving(&fork)?;
    let client = bounded("the fork hello", BrokerClient::connect(socket)).await?;
    let reply = seed_request(&client, &sha, &sparse, "ws").await?;
    assert_eq!(reply, Response::Denied(Denied::ForkPullRequest));

    let merge = Fixture::from_facts(
        facts_named(
            "merge_group",
            r#"{"kind": "merge_group", "queue_branch": "gh-readonly-queue/main"}"#,
        )?,
        |broker| {
            broker.set_work_dir(workdir.clone());
            broker
        },
    )?;
    let (socket, _server) = serving(&merge)?;
    let client = bounded("the merge hello", BrokerClient::connect(socket)).await?;
    let reply = seed_request(&client, &sha, &sparse, "ws").await?;
    assert_eq!(reply, Response::Denied(Denied::ReadOnlyEvent));

    let no_work = Fixture::new()?;
    let (socket, _server) = serving(&no_work)?;
    let client = bounded("the no-work hello", BrokerClient::connect(socket)).await?;
    let reply = seed_request(&client, &sha, &sparse, "ws").await?;
    assert!(
        matches!(&reply, Response::Failed { message } if message.contains("no job work directory")),
        "{reply:?}"
    );
    Ok(())
}
