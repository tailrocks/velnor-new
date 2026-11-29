// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, SystemTime};

use anyhow::Result;

use crate::exec_support::Scratch;
use crate::native_checkout::{Rig, finish, git};
use crate::native_checkout_env::wrapper_env;
use crate::native_checkout_repair::{object_path, overwrite};
use crate::native_checkout_walk::{checks_out, import, publish, started, warm};

const VERIFIED: &str = "--verify-objects";
const WALKED: &str = "\"cat-file\",\"--batch\"]";

fn unwritable_commit(rig: &Rig) -> Result<String> {
    let stream = format!(
        "commit refs/heads/main\ncommitter t <t@t> 1700000100 +0000\ndata 1\nx\nfrom {}\nM 644 inline {}\ndata 1\nz\n\n",
        rig.head,
        "n".repeat(300)
    );
    import(rig, &stream)?;
    publish(rig)?;
    git(&rig.root.join("work"), &["rev-parse", "main"])
}

fn fails_to_check_out(rig: &Rig, fixture: &str, sha: &str) -> Result<()> {
    let ran = rig.run(fixture, sha, &Scratch::new()?)?;
    assert_eq!(ran.code, Some(1), "{}\n{}", ran.stdout, ran.stderr);
    assert!(
        ran.stdout.contains("git checkout failed"),
        "{}\n{}",
        ran.stdout,
        ran.stderr
    );
    Ok(())
}

fn walks(rig: &Rig) -> usize {
    started(rig, WALKED)
}

#[test]
fn a_repeated_failure_on_a_sound_mirror_does_not_walk_the_window_again() -> Result<()> {
    let rig = Rig::new()?;
    let sha = unwritable_commit(&rig)?;
    for _ in 0..3 {
        fails_to_check_out(&rig, "checkout_depth2", &sha)?;
    }
    assert_eq!(walks(&rig), 1);
    assert_eq!(started(&rig, VERIFIED), 3);
    assert_eq!(rig.refetches(), 0);
    Ok(())
}

#[test]
fn a_sound_result_covers_only_the_window_it_checked() -> Result<()> {
    let rig = Rig::new()?;
    let sha = unwritable_commit(&rig)?;
    fails_to_check_out(&rig, "checkout_depth1", &sha)?;
    fails_to_check_out(&rig, "checkout_depth2", &sha)?;
    assert_eq!(walks(&rig), 1);
    fails_to_check_out(&rig, "checkout_depth2", &sha)?;
    assert_eq!(walks(&rig), 1);
    Ok(())
}

#[test]
fn a_sound_result_expires_after_a_day() -> Result<()> {
    let rig = Rig::new()?;
    let sha = unwritable_commit(&rig)?;
    fails_to_check_out(&rig, "checkout_depth2", &sha)?;
    let marker = rig.mirror().join("sound").join(format!("{sha}-last-2"));
    let recorded = std::fs::File::options().write(true).open(&marker)?;
    recorded.set_modified(SystemTime::now() - Duration::from_hours(23))?;
    fails_to_check_out(&rig, "checkout_depth2", &sha)?;
    assert_eq!(walks(&rig), 1);
    recorded.set_modified(SystemTime::now() - Duration::from_hours(25))?;
    fails_to_check_out(&rig, "checkout_depth2", &sha)?;
    assert_eq!(walks(&rig), 2);
    Ok(())
}

#[test]
fn a_stale_shallow_file_in_the_mirror_is_removed() -> Result<()> {
    let rig = Rig::new()?;
    let warm = rig.run("checkout_depth2", &rig.head, &Scratch::new()?)?;
    assert_eq!(warm.code, Some(0), "{}\n{}", warm.stdout, warm.stderr);
    let shallow = rig.mirror().join("shallow");
    std::fs::write(&shallow, format!("{}\n", rig.head))?;
    let scratch = Scratch::new()?;
    let ran = rig.run("checkout_depth2", &rig.head, &scratch)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert!(!shallow.exists(), "the mirror kept its shallow file");
    assert_eq!(
        git(&scratch.workspace(), &["rev-list", "--count", "HEAD"])?,
        "2"
    );
    Ok(())
}

#[test]
fn a_repair_drops_the_branches_the_job_does_not_fetch() -> Result<()> {
    let rig = Rig::new()?;
    let warm = rig.run("checkout_depth1", &rig.head, &Scratch::new()?)?;
    assert_eq!(warm.code, Some(0), "{}\n{}", warm.stdout, warm.stderr);
    git(&rig.mirror(), &["update-ref", "refs/heads/gone", &rig.head])?;
    let blob = git(
        &rig.mirror(),
        &["rev-parse", &format!("{}:second", rig.head)],
    )?;
    overwrite(&object_path(&rig.mirror(), &blob), b"")?;
    let ran = rig.run("checkout_depth1", &rig.head, &Scratch::new()?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(rig.refetches(), 1);
    assert!(
        git(
            &rig.mirror(),
            &["rev-parse", "--verify", "-q", "refs/heads/gone"]
        )
        .is_err(),
        "the mirror kept a branch the job does not fetch"
    );
    git(
        &rig.mirror(),
        &["rev-parse", "--verify", "-q", "refs/heads/main"],
    )?;
    Ok(())
}

#[test]
fn a_repair_replaces_a_branch_by_one_under_its_name() -> Result<()> {
    let rig = Rig::new()?;
    let warm = rig.run("checkout_depth1", &rig.head, &Scratch::new()?)?;
    assert_eq!(warm.code, Some(0), "{}\n{}", warm.stdout, warm.stderr);
    let mirror = rig.mirror();
    git(&mirror, &["update-ref", "-d", "refs/heads/main"])?;
    git(&mirror, &["update-ref", "refs/heads/main/part", &rig.head])?;
    let blob = git(&mirror, &["rev-parse", &format!("{}:second", rig.head)])?;
    overwrite(&object_path(&mirror, &blob), b"")?;
    let ran = rig.run("checkout_depth1", &rig.head, &Scratch::new()?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(rig.refetches(), 1);
    git(&mirror, &["rev-parse", "--verify", "-q", "refs/heads/main"])?;
    assert!(
        git(
            &mirror,
            &["rev-parse", "--verify", "-q", "refs/heads/main/part"]
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn a_sound_result_from_a_transient_failure_does_not_hide_later_damage_to_the_window() -> Result<()>
{
    let rig = Rig::new()?;
    let parent = rig.advance("parent")?;
    let tip = rig.advance("tip")?;
    warm(&rig, &tip)?;
    let transient = rig.root.join("transient");
    std::fs::write(&transient, "")?;
    wrapper_env(
        &rig.root,
        &format!(
            "case \" $* \" in *\" checkout-index \"*) [ -f '{}' ] && {{ echo 'No space left on device' >&2; exit 1; }};; esac\n",
            transient.display()
        ),
    )?;
    let job = rig.job_edit(
        "checkout_depth2",
        &tip,
        &rig.server_url(),
        &[("\"lit\": \"2\"", "\"lit\": \"3\"")],
    )?;
    let ran = finish(rig.start(&job, &Scratch::new()?)?)?;
    assert_eq!(ran.code, Some(1), "{}\n{}", ran.stdout, ran.stderr);
    std::fs::remove_file(&transient)?;
    let tree = git(&rig.mirror(), &["rev-parse", &format!("{parent}^{{tree}}")])?;
    overwrite(&object_path(&rig.mirror(), &tree), b"")?;
    checks_out(&rig, &tip, 3)?;
    assert_eq!(rig.refetches(), 1);
    Ok(())
}
