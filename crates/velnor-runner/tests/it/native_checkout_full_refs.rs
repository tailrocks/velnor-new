// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::exec_support::Scratch;
use crate::native_checkout::{Rig, finish, git};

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
