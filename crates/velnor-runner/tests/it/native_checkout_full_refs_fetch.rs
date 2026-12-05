// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::exec_support::Scratch;
use crate::native_checkout::{Rig, finish, git};
use crate::native_checkout_env::wrapper_env;
use crate::native_checkout_full_refs::{full_run, publish};

const TAGS_FROM_UPSTREAM: &str = "*\" fetch \"*\"/up/tailrocks/\"*\"+refs/tags/*:refs/tags/*\"*";
const MARKER: &str = "tags-injected";

fn fail_tags_fetch(rig: &Rig, only_without_refetch: bool) -> Result<()> {
    let skip = if only_without_refetch {
        "*\" --refetch \"*) ;;\n"
    } else {
        ""
    };
    wrapper_env(
        &rig.root,
        &format!(
            "case \" $* \" in\n{skip}{TAGS_FROM_UPSTREAM}) echo {MARKER} >&2; exit 128;;\nesac\n"
        ),
    )
}

fn tagged_rig() -> Result<Rig> {
    let rig = Rig::new()?;
    git(&rig.root.join("work"), &["tag", "v1", &rig.head])?;
    publish(&rig, &["v1"])?;
    Ok(rig)
}

#[test]
fn a_cold_full_checkout_fails_when_the_tags_cannot_be_fetched_even_if_the_commit_can() -> Result<()>
{
    let rig = tagged_rig()?;
    fail_tags_fetch(&rig, false)?;
    let (scratch, ran) = full_run(&rig, &rig.head)?;
    let log = format!("{}\n{}", ran.stdout, ran.stderr);
    assert_ne!(ran.code, Some(0), "{log}");
    assert!(log.contains(MARKER), "{log}");
    assert!(!scratch.workspace().join(".git").exists());
    Ok(())
}

#[test]
fn a_cold_full_checkout_recovers_from_a_transient_tags_fetch_failure() -> Result<()> {
    let rig = tagged_rig()?;
    fail_tags_fetch(&rig, true)?;
    let (scratch, ran) = full_run(&rig, &rig.head)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(git(&scratch.workspace(), &["tag"])?, "v1");
    assert_eq!(rig.refetches(), 1);
    Ok(())
}

#[test]
fn a_depth_one_checkout_still_succeeds_when_its_branch_fetch_fails_but_the_commit_arrives()
-> Result<()> {
    let rig = Rig::new()?;
    wrapper_env(
        &rig.root,
        "case \" $* \" in\n\
         *\" fetch \"*\"/up/tailrocks/\"*\"+refs/heads/main:refs/heads/main\"*) echo branch-injected >&2; exit 128;;\n\
         esac\n",
    )?;
    let job = rig.job("checkout_depth1", &rig.head, &rig.server_url())?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(git(&scratch.workspace(), &["rev-parse", "HEAD"])?, rig.head);
    assert_eq!(rig.refetches(), 0);
    Ok(())
}
