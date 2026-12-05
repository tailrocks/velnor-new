// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use super::{adopt_packs, adopt_refs};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("velnor-adopt-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("stage/objects/pack")).expect("stage");
    std::fs::create_dir_all(dir.join("mirror/objects/pack")).expect("mirror");
    dir
}

fn put(dir: &Path, name: &str, body: &str) {
    std::fs::write(dir.join(name), body).expect("write");
}

fn read(dir: &Path, name: &str) -> Option<String> {
    std::fs::read_to_string(dir.join(name)).ok()
}

#[tokio::test]
async fn an_orphan_index_is_replaced_by_the_staged_pair() {
    let root = scratch("orphan");
    let stage = root.join("stage/objects/pack");
    let mirror = root.join("mirror/objects/pack");
    put(&stage, "pack-a.idx", "staged idx");
    put(&stage, "pack-a.pack", "staged pack");
    put(&mirror, "pack-a.idx", "old idx");
    adopt_packs(&root.join("stage"), &root.join("mirror"))
        .await
        .expect("adopt");
    assert_eq!(read(&mirror, "pack-a.idx").as_deref(), Some("staged idx"));
    assert_eq!(read(&mirror, "pack-a.pack").as_deref(), Some("staged pack"));
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn a_complete_pair_is_left_alone() {
    let root = scratch("complete");
    let stage = root.join("stage/objects/pack");
    let mirror = root.join("mirror/objects/pack");
    put(&stage, "pack-a.idx", "staged idx");
    put(&stage, "pack-a.pack", "staged pack");
    put(&mirror, "pack-a.idx", "old idx");
    put(&mirror, "pack-a.pack", "old pack");
    adopt_packs(&root.join("stage"), &root.join("mirror"))
        .await
        .expect("adopt");
    assert_eq!(read(&mirror, "pack-a.idx").as_deref(), Some("old idx"));
    assert_eq!(read(&mirror, "pack-a.pack").as_deref(), Some("old pack"));
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn a_directory_posing_as_the_index_is_replaced() {
    let root = scratch("posing");
    let stage = root.join("stage/objects/pack");
    let mirror = root.join("mirror/objects/pack");
    put(&stage, "pack-a.idx", "staged idx");
    put(&stage, "pack-a.pack", "staged pack");
    std::fs::create_dir_all(mirror.join("pack-a.idx/inner")).expect("posing directory");
    put(&mirror, "pack-a.pack", "old pack");
    adopt_packs(&root.join("stage"), &root.join("mirror"))
        .await
        .expect("adopt");
    assert_eq!(read(&mirror, "pack-a.idx").as_deref(), Some("staged idx"));
    assert_eq!(read(&mirror, "pack-a.pack").as_deref(), Some("staged pack"));
    let _ = std::fs::remove_dir_all(&root);
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

async fn replaced_tag(name: &str, from: &str, to: &str) -> String {
    let root = scratch(name);
    std::fs::remove_dir_all(root.join("stage")).expect("clear stage");
    std::fs::remove_dir_all(root.join("mirror")).expect("clear mirror");
    let work = root.join("work");
    let stage = root.join("stage");
    let mirror = root.join("mirror");
    std::fs::create_dir_all(&work).expect("work");
    git(&work, &["init", "-q", "-b", "main"]);
    git(&work, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let id = git(&work, &["rev-parse", "HEAD"]);
    for (bare, tag) in [(&mirror, from), (&stage, to)] {
        git(
            &root,
            &[
                "clone",
                "-q",
                "--bare",
                "work",
                bare.to_str().expect("utf8"),
            ],
        );
        git(bare, &["update-ref", &format!("refs/tags/{tag}"), &id]);
    }
    adopt_refs(&stage, &mirror, true).await.expect("adopt refs");
    let tags = git(
        &mirror,
        &["for-each-ref", "--format=%(refname)", "refs/tags"],
    );
    let _ = std::fs::remove_dir_all(&root);
    tags
}

#[tokio::test]
async fn stale_tag_namespace_is_retired_for_a_nested_replacement() {
    assert_eq!(
        replaced_tag("tag-nested", "release", "release/v2").await,
        "refs/tags/release/v2"
    );
}

#[tokio::test]
async fn stale_tag_namespace_is_retired_for_a_flat_replacement() {
    assert_eq!(
        replaced_tag("tag-flat", "release/v2", "release").await,
        "refs/tags/release"
    );
}

#[tokio::test]
async fn a_stage_that_fetched_no_tags_retires_neither_tags_nor_foreign_namespaces() {
    let root = scratch("narrow");
    std::fs::remove_dir_all(root.join("stage")).expect("clear stage");
    std::fs::remove_dir_all(root.join("mirror")).expect("clear mirror");
    let work = root.join("work");
    let stage = root.join("stage");
    let mirror = root.join("mirror");
    std::fs::create_dir_all(&work).expect("work");
    git(&work, &["init", "-q", "-b", "main"]);
    git(&work, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let id = git(&work, &["rev-parse", "HEAD"]);
    for bare in [&mirror, &stage] {
        git(
            &root,
            &[
                "clone",
                "-q",
                "--bare",
                "work",
                bare.to_str().expect("utf8"),
            ],
        );
    }
    for kept in ["refs/tags/v1", "refs/pull/7/merge", "refs/velnor/sha/abc"] {
        git(&mirror, &["update-ref", kept, &id]);
    }
    git(&mirror, &["update-ref", "refs/heads/gone", &id]);
    adopt_refs(&stage, &mirror, false)
        .await
        .expect("adopt refs");
    let names = git(&mirror, &["for-each-ref", "--format=%(refname)"]);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(
        names,
        "refs/heads/main\nrefs/pull/7/merge\nrefs/tags/v1\nrefs/velnor/sha/abc"
    );
}

async fn narrow_adoption(name: &str, in_mirror: &[&str], in_stage: &[&str]) -> String {
    let root = scratch(name);
    std::fs::remove_dir_all(root.join("stage")).expect("clear stage");
    std::fs::remove_dir_all(root.join("mirror")).expect("clear mirror");
    let work = root.join("work");
    let stage = root.join("stage");
    let mirror = root.join("mirror");
    std::fs::create_dir_all(&work).expect("work");
    git(&work, &["init", "-q", "-b", "main"]);
    git(&work, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let id = git(&work, &["rev-parse", "HEAD"]);
    for (bare, tags) in [(&mirror, in_mirror), (&stage, in_stage)] {
        git(
            &root,
            &[
                "clone",
                "-q",
                "--bare",
                "work",
                bare.to_str().expect("utf8"),
            ],
        );
        for tag in tags {
            git(bare, &["update-ref", &format!("refs/tags/{tag}"), &id]);
        }
    }
    adopt_refs(&stage, &mirror, false)
        .await
        .expect("adopt refs");
    let tags = git(
        &mirror,
        &["for-each-ref", "--format=%(refname)", "refs/tags"],
    );
    let _ = std::fs::remove_dir_all(&root);
    tags
}

#[tokio::test]
async fn a_narrow_stage_keeps_a_tag_whose_name_only_shares_a_prefix_with_the_staged_one() {
    assert_eq!(
        narrow_adoption("boundary", &["rel", "releases", "v1"], &["release"]).await,
        "refs/tags/rel\nrefs/tags/release\nrefs/tags/releases\nrefs/tags/v1"
    );
}

#[tokio::test]
async fn a_narrow_stage_retires_exactly_the_tags_that_block_a_staged_tag_at_any_depth() {
    assert_eq!(
        narrow_adoption("collisions", &["a", "x/y", "keep"], &["a/b/c", "x"]).await,
        "refs/tags/a/b/c\nrefs/tags/keep\nrefs/tags/x"
    );
}
