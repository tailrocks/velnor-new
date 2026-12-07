// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use velnor_cache_rules::Scope;

use super::super::cache::{CacheOwner, owner_hash, scope_dir};
use super::super::proto::{Request, Response};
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
        let scopes: BTreeSet<PathBuf> = dirs.iter().skip(1).cloned().collect();
        assert_eq!(scopes, expected_scopes(&fixture.facts, &root), "{event}");
        for dir in &dirs {
            assert!(dir.is_dir(), "{dir:?} for {event}");
            assert!(
                dir == &mirror || dir.starts_with(&owner),
                "{dir:?} for {event}"
            );
        }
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
