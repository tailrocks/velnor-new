// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result};

use crate::exec_support::Scratch;
use crate::native_checkout::{Rig, finish, git};
use crate::native_checkout_modes::{owner_hash, push};

#[test]
fn an_explicit_ref_reads_the_new_upstream_tip_not_a_stale_mirror_ref() -> Result<()> {
    let rig = Rig::new()?;
    let work = rig.root.join("work");
    let upstream = rig.root.join("up/tailrocks/velnor-new.git");
    git(&work, &["checkout", "-q", "feature"])?;
    let first = git(&work, &["rev-parse", "HEAD"])?;
    push(&work, &upstream, "feature")?;
    let job = rig.job_edit(
        "checkout_ref_outputs",
        &rig.head,
        &rig.server_url(),
        &[("\"lit\": \"feature\"", "\"lit\": \"feature\"")],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(git(&scratch.workspace(), &["rev-parse", "HEAD"])?, first);
    let moved = crate::native_checkout::commit(&work, "feature-moved")?;
    push(&work, &upstream, "feature")?;
    let second = Scratch::new()?;
    let ran = finish(rig.start(&job, &second)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(git(&second.workspace(), &["rev-parse", "HEAD"])?, moved);
    assert_eq!(
        std::fs::read_to_string(second.workspace().join("feature-moved"))?,
        "feature-moved"
    );
    Ok(())
}

#[test]
fn a_recreated_repository_with_the_same_commit_gets_a_new_seed_partition() -> Result<()> {
    let rig = Rig::new()?;
    let first = Scratch::new()?;
    let ran = rig.run("checkout_depth1", &rig.head, &first)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    let fetches = rig.fetches();
    let facts = rig.root.join("trusted-recreated-id.json");
    std::fs::write(
        &facts,
        format!(
            r#"{{"repository_id": 2, "repository": "tailrocks/velnor-new", "server_url": "{}", "default_branch": "main", "sha": "{}", "run_id": 1, "run_attempt": 1, "event_name": "push", "event": {{"kind": "branch", "branch": "main"}}}}"#,
            rig.server_url(),
            rig.head
        ),
    )?;
    let job = rig.job("checkout_depth1", "a", &rig.server_url())?;
    let second = Scratch::new()?;
    let ran = finish(rig.start_trusted(&job, &facts, &second)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(
        rig.fetches(),
        fetches + 1,
        "the recreated repository reused the old seed"
    );
    let one = rig
        .store()
        .join("git-seeds")
        .join(owner_hash(&rig.server_url(), 1)?);
    let two = rig
        .store()
        .join("git-seeds")
        .join(owner_hash(&rig.server_url(), 2)?);
    assert_ne!(one, two);
    assert!(one.join(&rig.head).is_dir());
    assert!(two.join(&rig.head).is_dir());
    assert_eq!(git(&second.workspace(), &["rev-parse", "HEAD"])?, rig.head);
    Ok(())
}

#[test]
fn a_sparse_seed_is_distinct_from_the_full_seed_for_the_same_commit() -> Result<()> {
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
    let sparse_job = rig.job("checkout_sparse", &tip, &rig.server_url())?;
    let sparse = Scratch::new()?;
    let ran = finish(rig.start(&sparse_job, &sparse)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    let full_job = rig.job("checkout_depth1", &tip, &rig.server_url())?;
    let full = Scratch::new()?;
    let ran = finish(rig.start(&full_job, &full)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(git(&full.workspace(), &["rev-parse", "HEAD"])?, tip);
    assert!(full.workspace().join("drop/b.txt").is_file());
    let owner = rig
        .store()
        .join("git-seeds")
        .join(owner_hash(&rig.server_url(), 1)?);
    let keys: Vec<_> = std::fs::read_dir(owner.join(&tip))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<_>>()?;
    let seeds: Vec<_> = keys.iter().filter(|path| path.is_dir()).cloned().collect();
    assert_eq!(seeds.len(), 2, "{keys:?}");
    let sparse_seed = seeds
        .iter()
        .find(|seed| seed.join("keep/a.txt").is_file() && !seed.join("drop/b.txt").exists())
        .context("the sparse seed kept the excluded path")?;
    assert!(!sparse_seed.join("drop/b.txt").exists());
    let full_seed = seeds
        .iter()
        .find(|seed| seed.join("drop/b.txt").is_file())
        .context("the full seed is missing drop/b.txt")?;
    assert!(full_seed.join("keep/a.txt").is_file());
    assert!(sparse.workspace().join("keep/a.txt").is_file());
    assert!(!sparse.workspace().join("drop/b.txt").exists());
    std::fs::remove_file(rig.trace())?;
    let warm = Scratch::new()?;
    let ran = finish(rig.start(&sparse_job, &warm)?)?;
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

#[test]
fn a_tampered_or_incomplete_seed_is_never_cloned_and_is_replaced() -> Result<()> {
    for corrupt in ["bytes", "receipt", "tree"] {
        let rig = Rig::new()?;
        let scratch = Scratch::new()?;
        let ran = rig.run("checkout_depth1", &rig.head, &scratch)?;
        assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
        let owner = rig
            .store()
            .join("git-seeds")
            .join(owner_hash(&rig.server_url(), 1)?);
        let commit = owner.join(&rig.head);
        let seed = std::fs::read_dir(&commit)?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| path.is_dir())
            .context("the published seed directory")?;
        let receipt = seed.with_extension("vnr3");
        if corrupt == "bytes" {
            std::fs::write(seed.join("second"), "tampered")?;
        } else if corrupt == "tree" {
            std::fs::write(seed.join("second"), "evil!!")?;
            velnor_cow::ReceiptV3::of_tree(&seed)?.write_atomic(&receipt)?;
        } else {
            std::fs::remove_file(&receipt)?;
        }
        let _ = std::fs::remove_file(rig.trace());
        let second = Scratch::new()?;
        let ran = rig.run("checkout_depth1", &rig.head, &second)?;
        assert_eq!(ran.code, Some(0), "{corrupt}\n{}", ran.stdout);
        assert_eq!(
            std::fs::read_to_string(second.workspace().join("second"))?,
            "second",
            "{corrupt}: the tampered seed was cloned"
        );
        assert!(
            rig.trace().exists(),
            "{corrupt}: checkout did not repair the seed"
        );
        assert!(receipt.is_file(), "{corrupt}: the receipt was not restored");
        let _ = std::fs::remove_file(rig.trace());
        let third = Scratch::new()?;
        let ran = rig.run("checkout_depth1", &rig.head, &third)?;
        assert_eq!(ran.code, Some(0), "{corrupt}\n{}", ran.stdout);
        assert!(
            !rig.trace().exists(),
            "{corrupt}: the repaired seed still ran git: {}",
            std::fs::read_to_string(rig.trace()).unwrap_or_default()
        );
    }
    Ok(())
}
