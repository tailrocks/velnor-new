// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::native_checkout::{Rig, git};
use crate::native_checkout_env::wrapper_env;
use crate::native_checkout_full_refs::{full_checkout, full_run, publish};
use crate::native_checkout_repair::{object_path, overwrite};

const MARKER: &str = "stage-tags-injected";

fn warm_with_a_tag_and_damage_on_another_branch(rig: &Rig) -> Result<()> {
    let work = rig.root.join("work");
    git(&work, &["tag", "v1", &rig.head])?;
    publish(rig, &["v1", "feature"])?;
    full_checkout(rig, &rig.head)?;
    let mirror = rig.mirror();
    assert_eq!(git(&mirror, &["tag"])?, "v1");
    let blob = git(&mirror, &["rev-parse", "feature:feature"])?;
    overwrite(&object_path(&mirror, &blob), b"")?;
    Ok(())
}

#[test]
fn a_repair_whose_stage_cannot_fetch_tags_keeps_the_mirror_tags_and_heals_later() -> Result<()> {
    let rig = Rig::new()?;
    warm_with_a_tag_and_damage_on_another_branch(&rig)?;
    wrapper_env(
        &rig.root,
        &format!(
            "case \" $* \" in\n\
             *\" --refetch \"*\"/up/tailrocks/\"*\"+refs/tags/*:refs/tags/*\"*) echo {MARKER} >&2; exit 128;;\n\
             esac\n"
        ),
    )?;
    let (_, ran) = full_run(&rig, &rig.head)?;
    let log = format!("{}\n{}", ran.stdout, ran.stderr);
    assert_ne!(ran.code, Some(0), "{log}");
    assert!(log.contains(MARKER), "{log}");
    let mirror = rig.mirror();
    assert_eq!(git(&mirror, &["tag"])?, "v1");
    git(&mirror, &["rev-parse", "--verify", "refs/heads/main"])?;
    wrapper_env(&rig.root, "")?;
    let scratch = full_checkout(&rig, &rig.head)?;
    assert_eq!(git(&scratch.workspace(), &["tag"])?, "v1");
    Ok(())
}

#[test]
fn a_tag_deleted_upstream_is_pruned_when_a_full_checkout_repairs_the_mirror() -> Result<()> {
    let rig = Rig::new()?;
    warm_with_a_tag_and_damage_on_another_branch(&rig)?;
    let work = rig.root.join("work");
    let upstream = rig.root.join("up/tailrocks/velnor-new.git");
    git(
        &work,
        &["push", "-q", &upstream.to_string_lossy(), ":refs/tags/v1"],
    )?;
    wrapper_env(
        &rig.root,
        "case \" $* \" in\n\
         *\" --refetch \"*) ;;\n\
         *\" fetch \"*\"/up/tailrocks/\"*) echo transient >&2; exit 128;;\n\
         esac\n",
    )?;
    let scratch = full_checkout(&rig, &rig.head)?;
    assert_eq!(rig.refetches(), 1);
    assert_eq!(git(&rig.mirror(), &["tag"])?, "");
    assert_eq!(git(&scratch.workspace(), &["tag"])?, "");
    Ok(())
}
