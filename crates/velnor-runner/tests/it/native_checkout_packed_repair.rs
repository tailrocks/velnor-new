// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::exec_support::Scratch;
use crate::native_checkout::{Rig, finish, git};
use crate::native_checkout_env::wrapper_env;
use crate::native_checkout_marker::{is_locked, lock_of, wait_for};
use crate::native_checkout_packed::{
    assert_mirror_verifies, corrupt_packed, damage_packed, loose_of, repairs_with_loose_copies,
    run_checked_out, warm,
};
use crate::native_checkout_repair::assert_workspace_intact;

#[test]
fn several_corrupt_packed_objects_are_repaired_by_one_job() -> Result<()> {
    let rig = Rig::new()?;
    let live = warm(&rig, &rig.head)?;
    let specs = [
        format!("{}:second", rig.head),
        format!("{}:first", rig.head),
        format!("{}^{{tree}}", rig.head),
    ];
    repairs_with_loose_copies(&rig, &live, &rig.head, &specs, 3, "second", b"second")
}

#[test]
fn a_second_damage_after_a_repair_keeps_the_first_repair() -> Result<()> {
    let rig = Rig::new()?;
    let live = warm(&rig, &rig.head)?;
    let mirror = rig.mirror();
    let first = corrupt_packed(&mirror, &format!("{}:second", rig.head), 3)?;
    run_checked_out(&rig, &rig.head, "second", b"second")?;
    assert!(loose_of(&mirror, &first.id).is_file(), "no first repair");
    let second = damage_packed(&mirror, &format!("{}:first", rig.head), 3)?;
    run_checked_out(&rig, &rig.head, "second", b"second")?;
    assert!(loose_of(&mirror, &second.id).is_file(), "no second repair");
    assert!(
        loose_of(&mirror, &first.id).is_file(),
        "the first repair is gone"
    );
    git(&live.workspace(), &["cat-file", "-p", &first.id])?;
    assert_mirror_verifies(&mirror, &rig.head)?;
    let mut lock = mirror.clone().into_os_string();
    lock.push(".lock");
    assert_eq!(std::fs::metadata(lock)?.len(), 0);
    assert_workspace_intact(&live)
}

#[test]
fn a_corrupt_packed_blob_is_repaired_in_a_mirror_that_holds_more_than_the_job_fetches() -> Result<()>
{
    let rig = Rig::new()?;
    warm(&rig, &rig.merge)?;
    let live = warm(&rig, &rig.head)?;
    git(&rig.mirror(), &["cat-file", "-e", &rig.merge])?;
    let spec = format!("{}:second", rig.head);
    repairs_with_loose_copies(&rig, &live, &rig.head, &[spec], 3, "second", b"second")
}

#[test]
fn a_repair_writer_that_outlives_its_killed_runner_keeps_the_mirror_lock() -> Result<()> {
    let rig = Rig::new()?;
    warm(&rig, &rig.head)?;
    let mirror = rig.mirror();
    let damaged = corrupt_packed(&mirror, &format!("{}:second", rig.head), 3)?;
    let writing = rig.root.join("writing");
    wrapper_env(
        &rig.root,
        &format!(
            "case \" $* \" in *\" hash-object \"*) touch '{}'; sleep 8;; esac\n",
            writing.display()
        ),
    )?;
    let job = rig.job("checkout_depth1", &rig.head, &rig.server_url())?;
    let runner = rig.start(&job, &Scratch::new()?)?;
    wait_for(&writing);
    assert!(writing.exists(), "the repair never reached its writer");
    let killed = Command::new("kill")
        .args(["-KILL", &runner.id().to_string()])
        .status()?;
    assert!(killed.success());
    finish(runner)?;
    std::thread::sleep(Duration::from_millis(500));
    let lock = lock_of(&rig);
    assert!(is_locked(&lock)?, "the lock went with the killed runner");
    let deadline = Instant::now() + Duration::from_secs(60);
    while is_locked(&lock)? && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!is_locked(&lock)?, "the surviving writer never ended");
    wrapper_env(&rig.root, "")?;
    run_checked_out(&rig, &rig.head, "second", b"second")?;
    assert!(loose_of(&mirror, &damaged.id).is_file(), "no repair");
    assert_mirror_verifies(&mirror, &rig.head)
}
