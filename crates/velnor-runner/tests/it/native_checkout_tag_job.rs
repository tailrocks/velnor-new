// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::exec_support::{Ran, Scratch};
use crate::native_checkout::{Rig, finish, git};

fn tag_job(rig: &Rig, tag: &str, sha: &str) -> Result<(Scratch, Ran)> {
    let edits = [(
        "\"s\": \"refs/heads/main\"",
        &*format!("\"s\": \"refs/tags/{tag}\""),
    )];
    let job = rig.job_edit("checkout_depth1", sha, &rig.server_url(), &edits)?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    Ok((scratch, ran))
}

fn replaces_a_tag_by_another(old: &str, new: &str) -> Result<()> {
    let rig = Rig::new()?;
    let work = rig.root.join("work");
    let upstream = rig
        .root
        .join("up/tailrocks/velnor-new.git")
        .to_string_lossy()
        .into_owned();
    git(&work, &["tag", old, &rig.head])?;
    git(
        &work,
        &["push", "-q", &upstream, &format!("refs/tags/{old}")],
    )?;
    let (_, warm) = tag_job(&rig, old, &rig.head)?;
    assert_eq!(warm.code, Some(0), "{}\n{}", warm.stdout, warm.stderr);
    let mirror = rig.mirror();
    assert_eq!(git(&mirror, &["tag"])?, old);

    git(
        &work,
        &["push", "-q", &upstream, &format!(":refs/tags/{old}")],
    )?;
    git(&work, &["tag", "-d", old])?;
    let next = rig.advance("third")?;
    git(&work, &["tag", new, &next])?;
    git(
        &work,
        &["push", "-q", &upstream, &format!("refs/tags/{new}")],
    )?;
    assert_eq!(git(&mirror, &["tag"])?, old);

    let (_, fallback) = tag_job(&rig, new, &next)?;
    assert_eq!(
        fallback.code,
        Some(0),
        "{}\n{}",
        fallback.stdout,
        fallback.stderr
    );
    assert_eq!(git(&mirror, &["tag"])?, old);

    let id = git(&mirror, &["rev-parse", &format!("{next}:first")])?;
    std::fs::remove_file(mirror.join("objects").join(&id[..2]).join(&id[2..]))?;
    let (scratch, ran) = tag_job(&rig, new, &next)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(git(&scratch.workspace(), &["rev-parse", "HEAD"])?, next);
    assert_eq!(git(&mirror, &["tag"])?, new);
    assert_eq!(rig.refetches(), 1);
    Ok(())
}

#[test]
fn a_tag_job_survives_the_replacement_of_its_tag_by_a_nested_one() -> Result<()> {
    replaces_a_tag_by_another("a", "a/b/c")
}

#[test]
fn a_tag_job_survives_the_replacement_of_its_tag_by_a_flat_one() -> Result<()> {
    replaces_a_tag_by_another("a/b/c", "a")
}
