// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use anyhow::{Context, Result};

use crate::exec_support::Scratch;
use crate::native_checkout::{Rig, finish, git};

pub(super) fn owner_hash(server_url: &str, repository_id: u64) -> Result<String> {
    velnor_runner::broker_testing::cache_owner_hash(server_url, repository_id)
}

pub(super) fn push(work: &Path, upstream: &Path, refspec: &str) -> Result<()> {
    git(work, &["push", "-q", &upstream.to_string_lossy(), refspec])?;
    Ok(())
}

#[test]
fn ref_input_checks_out_a_branch_a_tag_and_a_commit_and_sets_outputs() -> Result<()> {
    let rig = Rig::new()?;
    let work = rig.root.join("work");
    let upstream = rig.root.join("up/tailrocks/velnor-new.git");
    let feature = git(&work, &["rev-parse", "feature"])?;
    push(&work, &upstream, "feature")?;
    git(&work, &["tag", "v1", &rig.head])?;
    push(&work, &upstream, "refs/tags/v1")?;
    for (input, commit, reference) in [
        ("feature", feature.as_str(), "refs/heads/feature"),
        ("v1", rig.head.as_str(), "refs/tags/v1"),
        (&rig.head, rig.head.as_str(), rig.head.as_str()),
    ] {
        let job = rig.job_edit(
            "checkout_ref_outputs",
            &rig.head,
            &rig.server_url(),
            &[("\"lit\": \"feature\"", &format!("\"lit\": \"{input}\""))],
        )?;
        let scratch = Scratch::new()?;
        let ran = finish(rig.start(&job, &scratch)?)?;
        assert_eq!(ran.code, Some(0), "{input}\n{}\n{}", ran.stdout, ran.stderr);
        let line = format!("outputs commit={commit} ref={reference}");
        assert!(ran.has_line(&line), "{line}\n{}", ran.stdout);
        assert_eq!(git(&scratch.workspace(), &["rev-parse", "HEAD"])?, commit);
    }
    Ok(())
}

#[test]
fn sparse_checkout_cone_and_no_cone_keep_only_the_selected_paths() -> Result<()> {
    let rig = Rig::new()?;
    let work = rig.root.join("work");
    std::fs::create_dir_all(work.join("keep"))?;
    std::fs::create_dir_all(work.join("drop"))?;
    std::fs::write(work.join("keep/a.txt"), "kept")?;
    std::fs::write(work.join("drop/b.txt"), "dropped")?;
    git(&work, &["add", "keep", "drop"])?;
    git(&work, &["commit", "-q", "-m", "dirs"])?;
    let tip = git(&work, &["rev-parse", "HEAD"])?;
    let upstream = rig.root.join("up/tailrocks/velnor-new.git");
    push(&work, &upstream, "main")?;
    let cone = rig.job("checkout_sparse", &tip, &rig.server_url())?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&cone, &scratch)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    let workspace = scratch.workspace();
    assert!(workspace.join("keep/a.txt").is_file());
    assert!(!workspace.join("drop/b.txt").exists());
    assert!(workspace.join("first").is_file());
    assert_eq!(git(&workspace, &["status", "--porcelain"])?, "");
    assert_eq!(git(&workspace, &["rev-parse", "HEAD"])?, tip);
    let no_cone = rig.job_edit(
        "checkout_sparse",
        &tip,
        &rig.server_url(),
        &[
            ("\"lit\": \"keep\"", "\"lit\": \"drop/b.txt\""),
            ("\"lit\": \"true\"", "\"lit\": \"false\""),
        ],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&no_cone, &scratch)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    let workspace = scratch.workspace();
    assert!(workspace.join("drop/b.txt").is_file());
    assert!(!workspace.join("keep/a.txt").exists());
    assert_eq!(git(&workspace, &["status", "--porcelain"])?, "");
    Ok(())
}

#[test]
fn warm_checkout_clones_the_seed_without_running_git() -> Result<()> {
    let rig = Rig::new()?;
    let scratch = Scratch::new()?;
    let ran = rig.run("checkout_depth1", &rig.head, &scratch)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    let owner = owner_hash(&rig.server_url(), 1)?;
    let owner_root = rig.store().join("git-seeds").join(&owner);
    let commit_root = owner_root.join(&rig.head);
    let entries: Vec<_> = std::fs::read_dir(&commit_root)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<_>>()?;
    let seeds: Vec<_> = entries
        .iter()
        .filter(|path| path.is_dir())
        .cloned()
        .collect();
    assert_eq!(seeds.len(), 1, "{entries:?}");
    let receipt = seeds[0].with_extension("vnr3");
    assert!(receipt.is_file(), "{receipt:?}");
    assert_eq!(
        std::fs::read_to_string(seeds[0].join(".git/HEAD"))?.trim(),
        rig.head
    );
    std::fs::remove_file(rig.trace())?;
    let scratch = Scratch::new()?;
    let ran = rig.run("checkout_depth1", &rig.head, &scratch)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert!(
        !rig.trace().exists(),
        "the warm seed checkout ran git: {}",
        std::fs::read_to_string(rig.trace()).unwrap_or_default()
    );
    assert_eq!(git(&scratch.workspace(), &["rev-parse", "HEAD"])?, rig.head);
    assert_eq!(
        std::fs::read_to_string(scratch.workspace().join("second"))?,
        "second"
    );
    assert_eq!(git(&scratch.workspace(), &["status", "--porcelain"])?, "");
    Ok(())
}

#[test]
fn checkout_stamps_the_local_repository_safety_config() -> Result<()> {
    let rig = Rig::new()?;
    let scratch = Scratch::new()?;
    let ran = rig.run("checkout_depth1", &rig.head, &scratch)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    let workspace = scratch.workspace();
    for (key, value) in [
        ("core.fsmonitor", "false"),
        ("gc.auto", "0"),
        ("maintenance.auto", "false"),
        ("fetch.writeCommitGraph", "false"),
    ] {
        assert_eq!(
            git(&workspace, &["config", "--local", "--get", key]).context(key)?,
            value,
            "{key}"
        );
    }
    let warm = Scratch::new()?;
    let ran = rig.run("checkout_depth1", &rig.head, &warm)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(
        git(
            &warm.workspace(),
            &["config", "--local", "--get", "core.fsmonitor"]
        )?,
        "false"
    );
    Ok(())
}

#[test]
fn a_recreated_upstream_at_a_new_commit_is_fetched_and_checked_out() -> Result<()> {
    let rig = Rig::new()?;
    let scratch = Scratch::new()?;
    let ran = rig.run("checkout_depth1", &rig.head, &scratch)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    let upstream = rig.root.join("up/tailrocks/velnor-new.git");
    std::fs::remove_dir_all(&upstream)?;
    std::fs::create_dir_all(&upstream)?;
    git(&upstream, &["init", "-q", "--bare"])?;
    let work = rig.root.join("recreated");
    std::fs::create_dir_all(&work)?;
    git(&work, &["init", "-q", "-b", "main"])?;
    let fresh = crate::native_checkout::commit(&work, "recreated")?;
    git(&work, &["push", "-q", &upstream.to_string_lossy(), "main"])?;
    let facts = rig.root.join("trusted-recreate.json");
    std::fs::write(
        &facts,
        format!(
            r#"{{"repository_id": 1, "repository": "tailrocks/velnor-new", "server_url": "{}", "default_branch": "main", "sha": "{fresh}", "run_id": 1, "run_attempt": 1, "event_name": "push", "event": {{"kind": "branch", "branch": "main"}}}}"#,
            rig.server_url()
        ),
    )?;
    let job = rig.job("checkout_depth1", "a", &rig.server_url())?;
    let fetches = rig.fetches();
    let replacement = Scratch::new()?;
    let ran = finish(rig.start_trusted(&job, &facts, &replacement)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(rig.fetches(), fetches + 1);
    assert_eq!(
        git(&replacement.workspace(), &["rev-parse", "HEAD"])?,
        fresh
    );
    assert_eq!(
        std::fs::read_to_string(replacement.workspace().join("recreated"))?,
        "recreated"
    );
    Ok(())
}

#[test]
fn a_second_server_gets_its_own_seed_partition() -> Result<()> {
    let rig = Rig::new()?;
    let first = Scratch::new()?;
    let ran = rig.run("checkout_depth1", &rig.head, &first)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    let other = rig.root.join("up2/tailrocks/velnor-new.git");
    std::fs::create_dir_all(&other)?;
    git(&other, &["init", "-q", "--bare"])?;
    let work = rig.root.join("work");
    git(&work, &["push", "-q", &other.to_string_lossy(), "main"])?;
    let second_url = format!("file://{}", rig.root.join("up2").display());
    let one = rig
        .store()
        .join("git-seeds")
        .join(owner_hash(&rig.server_url(), 1)?);
    let two = rig
        .store()
        .join("git-seeds")
        .join(owner_hash(&second_url, 1)?);
    assert_ne!(one, two);
    assert!(one.join(&rig.head).is_dir());
    assert!(!two.join(&rig.head).exists());
    let fetches = rig.fetches();
    let facts = rig.root.join("trusted-server.json");
    std::fs::write(
        &facts,
        format!(
            r#"{{"repository_id": 1, "repository": "tailrocks/velnor-new", "server_url": "{second_url}", "default_branch": "main", "sha": "{}", "run_id": 1, "run_attempt": 1, "event_name": "push", "event": {{"kind": "branch", "branch": "main"}}}}"#,
            rig.head
        ),
    )?;
    let job = rig.job("checkout_depth1", "a", &second_url)?;
    let second = Scratch::new()?;
    let ran = finish(rig.start_trusted(&job, &facts, &second)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(git(&second.workspace(), &["rev-parse", "HEAD"])?, rig.head);
    assert_eq!(
        std::fs::read_to_string(second.workspace().join("second"))?,
        "second"
    );
    assert!(
        rig.fetches() > fetches,
        "the second server reused the first seed"
    );
    assert!(one.join(&rig.head).is_dir());
    assert!(two.join(&rig.head).is_dir());
    Ok(())
}

#[test]
fn seeds_are_not_used_for_a_full_history_checkout() -> Result<()> {
    let rig = Rig::new()?;
    let job = rig.job_edit(
        "checkout_depth1",
        &rig.head,
        &rig.server_url(),
        &[("\"lit\": \"1\"", "\"lit\": \"0\"")],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(
        git(&scratch.workspace(), &["rev-list", "--count", "HEAD"])?,
        "2"
    );
    let owner = rig
        .store()
        .join("git-seeds")
        .join(owner_hash(&rig.server_url(), 1)?);
    assert!(!owner.exists());
    Ok(())
}

#[test]
fn a_cold_checkout_with_sparse_patterns_publishes_a_distinct_seed() -> Result<()> {
    let rig = Rig::new()?;
    let work = rig.root.join("work");
    std::fs::create_dir_all(work.join("keep"))?;
    std::fs::create_dir_all(work.join("drop"))?;
    std::fs::write(work.join("keep/a.txt"), "kept")?;
    std::fs::write(work.join("drop/b.txt"), "dropped")?;
    git(&work, &["add", "keep", "drop"])?;
    git(&work, &["commit", "-q", "-m", "keep"])?;
    let tip = git(&work, &["rev-parse", "HEAD"])?;
    let upstream = rig.root.join("up/tailrocks/velnor-new.git");
    push(&work, &upstream, "main")?;
    let job = rig.job("checkout_sparse", &tip, &rig.server_url())?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    let owner = rig
        .store()
        .join("git-seeds")
        .join(owner_hash(&rig.server_url(), 1)?);
    let entries: Vec<_> = std::fs::read_dir(owner.join(&tip))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<_>>()?;
    let seeds: Vec<_> = entries
        .iter()
        .filter(|path| path.is_dir())
        .cloned()
        .collect();
    assert_eq!(seeds.len(), 1, "{entries:?}");
    assert!(seeds[0].join("keep/a.txt").is_file());
    assert!(!seeds[0].join("drop/b.txt").exists());
    std::fs::remove_file(rig.trace())?;
    let warm = Scratch::new()?;
    let ran = finish(rig.start(&job, &warm)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert!(warm.workspace().join("keep/a.txt").is_file());
    assert!(!warm.workspace().join("drop/b.txt").exists());
    assert_eq!(git(&warm.workspace(), &["rev-parse", "HEAD"])?, tip);
    assert!(
        !rig.trace().exists(),
        "the warm sparse seed checkout ran git: {}",
        std::fs::read_to_string(rig.trace()).unwrap_or_default()
    );
    Ok(())
}
