// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::exec_support::Scratch;
use crate::native_checkout::{Rig, commit, finish, git};
use crate::native_checkout_repair::{object_path, overwrite};

fn publish(rig: &Rig, refs: &[&str]) -> Result<()> {
    let work = rig.root.join("work");
    let upstream = rig.root.join("up/tailrocks/velnor-new.git");
    let mut args = vec!["push", "-q"];
    let target = upstream.to_string_lossy().into_owned();
    args.push(&target);
    args.extend(refs);
    git(&work, &args)?;
    Ok(())
}

#[test]
fn full_depth_checkout_has_tags_and_remote_heads() -> Result<()> {
    let rig = Rig::new()?;
    git(&rig.root.join("work"), &["tag", "v1", &rig.head])?;
    publish(&rig, &["v1", "feature"])?;
    let job = rig.job_edit(
        "checkout_depth1",
        &rig.merge,
        &rig.server_url(),
        &[("\"lit\": \"1\"", "\"lit\": \"0\"")],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    let workspace = scratch.workspace();
    assert_eq!(git(&workspace, &["tag"])?, "v1");
    assert!(git(&workspace, &["describe", "--tags"])?.starts_with("v1"));
    let remote = git(&workspace, &["branch", "-r"])?;
    assert!(remote.contains("origin/feature"), "{remote}");
    assert!(remote.contains("origin/main"), "{remote}");
    Ok(())
}

fn full_checkout(rig: &Rig, sha: &str) -> Result<Scratch> {
    let job = rig.job_edit(
        "checkout_depth1",
        sha,
        &rig.server_url(),
        &[("\"lit\": \"1\"", "\"lit\": \"0\"")],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    Ok(scratch)
}

#[test]
fn a_full_checkout_of_an_intact_branch_survives_damage_on_another_branch() -> Result<()> {
    let rig = Rig::new()?;
    publish(&rig, &["feature"])?;
    full_checkout(&rig, &rig.head)?;
    let mirror = rig.mirror();
    let blob = git(&mirror, &["rev-parse", "feature:feature"])?;
    std::fs::remove_file(object_path(&mirror, &blob))?;
    let scratch = full_checkout(&rig, &rig.head)?;
    assert_eq!(rig.refetches(), 1);
    assert_eq!(git(&scratch.workspace(), &["rev-parse", "HEAD"])?, rig.head);
    Ok(())
}

fn tag_only_commit(rig: &Rig) -> Result<String> {
    let work = rig.root.join("work");
    git(&work, &["checkout", "-q", "-b", "side", &rig.head])?;
    let tagged = commit(&work, "tagged")?;
    git(&work, &["tag", "v1", &tagged])?;
    publish(rig, &["v1"])?;
    git(&work, &["checkout", "-q", "main"])?;
    git(&work, &["branch", "-q", "-D", "side"])?;
    Ok(tagged)
}

#[test]
fn a_repair_started_by_a_full_checkout_also_restores_objects_only_a_tag_reaches() -> Result<()> {
    let rig = Rig::new()?;
    let tagged = tag_only_commit(&rig)?;
    full_checkout(&rig, &rig.head)?;
    let mirror = rig.mirror();
    let main_blob = git(&mirror, &["rev-parse", &format!("{}:second", rig.head)])?;
    let tag_blob = git(&mirror, &["rev-parse", &format!("{tagged}:tagged")])?;
    for blob in [&main_blob, &tag_blob] {
        overwrite(&object_path(&mirror, blob), b"")?;
    }
    let scratch = full_checkout(&rig, &rig.head)?;
    assert_eq!(rig.refetches(), 1);
    git(&mirror, &["rev-list", "--objects", "--quiet", "v1"])?;
    assert_eq!(git(&scratch.workspace(), &["tag"])?, "v1");
    Ok(())
}
