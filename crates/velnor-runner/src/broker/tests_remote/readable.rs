// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use velnor_cache_rules::Scope;

use super::super::cache::{CacheOwner, owner_hash, scope_dir};
use super::super::proto::{Request, Response};
use super::super::seed;
use super::super::tests::{Fixture, TAR, facts_of};
use super::super::{TrustedFacts, mirror_path};
use super::upstream::{Upstream, refs};
use super::{Side, bounded, done, put};

const RELEASE: &str = r#"{"kind": "branch", "branch": "release"}"#;
const SAME_REPOSITORY: &str =
    r#"{"kind": "pull_request", "number": 7, "base_branch": "main", "head": "same_repository"}"#;

#[tokio::test]
async fn runner_save_path_publishes_for_allowed_event() -> Result<()> {
    let side = Side::remote(facts_of(RELEASE)?).await?;
    let response = bounded("the upload", put(&side.store, "k-1", TAR)).await;
    assert_eq!(
        response,
        Response::Published {
            scope: "refs/heads/release".to_owned()
        }
    );
    let entry = side.fixture.entry("k-1")?;
    assert!(
        entry.starts_with(scope_dir(
            &side.fixture.root(),
            &CacheOwner::of(&side.fixture.facts),
            &Scope("refs/heads/release".to_owned()),
        )),
        "{entry:?}"
    );
    assert_eq!(fs::read(entry.join("data.tar"))?, TAR);
    Ok(())
}

#[tokio::test]
async fn a_fetch_into_a_precreated_empty_mirror_directory_succeeds() -> Result<()> {
    let upstream = Upstream::new()?;
    let side = Side::remote(upstream.facts()?).await?;
    let dirs = side.fixture.broker.read_only_dirs()?;
    let mirror = dirs.first().expect("the mirror directory");
    assert!(fs::read_dir(mirror)?.next().is_none(), "{mirror:?}");
    let response = bounded(
        "the fetch",
        side.store.request(Request::FetchMirror {
            token: None,
            all_refs: false,
        }),
    )
    .await;
    assert_eq!(response, done());
    assert!(refs(mirror)?.contains(&upstream.sha));
    Ok(())
}

fn expected_scopes(facts: &TrustedFacts, root: &std::path::Path) -> BTreeSet<PathBuf> {
    let owner = CacheOwner::of(facts);
    facts
        .cache_access()
        .read
        .iter()
        .map(|scope| scope_dir(root, &owner, scope))
        .collect()
}

#[test]
fn read_only_dirs_cover_the_mirror_and_the_readable_scopes() -> Result<()> {
    for event in [super::super::tests::BRANCH, SAME_REPOSITORY] {
        let fixture = Fixture::with(event, |broker| broker)?;
        let root = fixture.root();
        let dirs = fixture.broker.read_only_dirs()?;
        let mirror = mirror_path(&root, &fixture.facts)?;
        let owner = root
            .join("cache")
            .join("v1")
            .join(owner_hash(&CacheOwner::of(&fixture.facts)));
        assert_eq!(dirs.first(), Some(&mirror), "{event}");
        let seeds = seed::owner_root(&root, &seed::owner_hash_for(&fixture.facts));
        let mut expected = expected_scopes(&fixture.facts, &root);
        expected.insert(seeds.clone());
        let scopes: BTreeSet<PathBuf> = dirs.iter().skip(1).cloned().collect();
        assert_eq!(scopes, expected, "{event}");
        for dir in &dirs {
            assert!(dir.is_dir(), "{dir:?} for {event}");
            assert!(
                dir == &mirror || dir == &seeds || dir.starts_with(&owner),
                "{dir:?} for {event}"
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn only_an_in_process_store_takes_the_mirror_lease_itself() -> Result<()> {
    let absent =
        std::env::temp_dir().join(format!("velnor-no-parent-{}/m.git", uuid::Uuid::new_v4()));
    let remote = Side::remote(facts_of(super::super::tests::BRANCH)?).await?;
    assert!(remote.store.lease(&absent).await?.is_none());
    let local = Side::local(facts_of(super::super::tests::BRANCH)?)?;
    assert!(local.store.lease(&absent).await.is_err());
    let present = local.fixture.root().join("m.git");
    fs::create_dir_all(local.fixture.root())?;
    assert!(local.store.lease(&present).await?.is_some());
    Ok(())
}

const SAME_REPOSITORY_OF_RELEASE: &str =
    r#"{"kind": "pull_request", "number": 7, "base_branch": "release", "head": "same_repository"}"#;

#[test]
fn a_same_repository_pull_requests_dirs_are_exactly_its_pull_base_and_default_scopes() -> Result<()>
{
    let fixture = Fixture::with(SAME_REPOSITORY_OF_RELEASE, |broker| broker)?;
    let root = fixture.root();
    let owner = CacheOwner::of(&fixture.facts);
    let literal: BTreeSet<PathBuf> = ["refs/pull/7/merge", "refs/heads/release", "refs/heads/main"]
        .into_iter()
        .map(|scope| scope_dir(&root, &owner, &Scope(scope.to_owned())))
        .collect();
    let dirs = fixture.broker.read_only_dirs()?;
    assert_eq!(dirs.first(), Some(&mirror_path(&root, &fixture.facts)?));
    let mut expected = literal;
    expected.insert(seed::owner_root(
        &root,
        &seed::owner_hash_for(&fixture.facts),
    ));
    assert_eq!(
        dirs.iter().skip(1).cloned().collect::<BTreeSet<_>>(),
        expected
    );
    assert_eq!(dirs.len(), 5);
    Ok(())
}

#[test]
fn only_the_owner_partitioned_seed_subtree_is_mounted_read_only() -> Result<()> {
    for event in [super::super::tests::BRANCH, SAME_REPOSITORY] {
        let fixture = Fixture::with(event, |broker| broker)?;
        let root = fixture.root();
        let dirs = fixture.broker.read_only_dirs()?;
        let seeds_root = root.join(seed::SEEDS);
        let seeds: Vec<&PathBuf> = dirs
            .iter()
            .filter(|dir| dir.starts_with(&seeds_root))
            .collect();
        let expected = seed::owner_root(&root, &seed::owner_hash_for(&fixture.facts));
        assert_eq!(seeds, vec![&expected], "{event}");
        assert!(!dirs.contains(&seeds_root), "{event}");
        let name = expected
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        assert_eq!(name.len(), 64, "{name}");
        assert!(name.bytes().all(|byte| byte.is_ascii_hexdigit()), "{name}");
        assert!(
            !dirs
                .iter()
                .any(|dir| { dir.starts_with(&seeds_root) && !dir.starts_with(&expected) })
        );
    }
    Ok(())
}

#[test]
fn a_fork_pull_request_gets_no_git_and_no_cache_directory() -> Result<()> {
    let fixture = Fixture::with(super::super::tests::FORK, |broker| broker)?;
    let root = fixture.root();
    assert_eq!(fixture.broker.read_only_dirs()?, Vec::<PathBuf>::new());
    assert!(!mirror_path(&root, &fixture.facts)?.exists());
    assert!(!root.join("cache").exists());
    Ok(())
}
