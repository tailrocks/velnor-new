// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::native_checkout::{Rig, git};
use crate::native_checkout_env::wrapper_env;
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
fn the_object_writer_of_a_packed_repair_inherits_the_mirror_lock() -> Result<()> {
    let rig = Rig::new()?;
    let live = warm(&rig, &rig.head)?;
    let marker = rig.root.join("writer-held-the-lock");
    wrapper_env(
        &rig.root,
        &format!(
            "case \" $* \" in *\" hash-object \"*) [ -f /dev/stdin ] && : > '{}';; esac\n",
            marker.display()
        ),
    )?;
    let spec = format!("{}:second", rig.head);
    repairs_with_loose_copies(&rig, &live, &rig.head, &[spec], 3, "second", b"second")?;
    assert!(marker.is_file(), "the writer had no lock descriptor");
    Ok(())
}
