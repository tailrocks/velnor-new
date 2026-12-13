// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::fs;
use std::os::fd::AsFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

use anyhow::{Result, anyhow};

use super::publish::SYNCED;
use super::safe_fs::{enter_directory_as, open_path};
use super::tests::{Fixture, Scratch, published};

#[test]
fn entering_a_directory_reports_whether_it_was_created() -> Result<()> {
    let scratch = Scratch::new()?;
    let root = open_path(&scratch.0)?;
    let name = OsStr::new("d");
    let (_, first) = enter_directory_as(root.as_fd(), name, 0o755)?;
    let (_, second) = enter_directory_as(root.as_fd(), name, 0o755)?;
    assert_eq!((first, second), (true, false));
    Ok(())
}

fn repairs_of(identity: (u64, u64)) -> Result<usize> {
    let synced = SYNCED
        .lock()
        .map_err(|_| anyhow!("the sync record is poisoned"))?;
    Ok(synced
        .iter()
        .filter(|seen| seen.what == "a repaired cache directory" && seen.identity == identity)
        .count())
}

#[tokio::test]
async fn repaired_directory_mode_is_synced() -> Result<()> {
    let fixture = Fixture::new()?;
    let response = fixture.upload("k-1", &[b'x'; 10]).await;
    assert!(published(&response), "{response:?}");
    let entry = fixture.entry("k-1")?;
    let scope = entry
        .parent()
        .ok_or_else(|| anyhow!("an entry has no scope directory"))?;
    fs::set_permissions(scope, fs::Permissions::from_mode(0o777))?;
    let stat = fs::metadata(scope)?;
    let identity = (stat.dev(), stat.ino());
    assert_eq!(repairs_of(identity)?, 0);
    let response = fixture.upload("k-2", &[b'x'; 10]).await;
    assert!(published(&response), "{response:?}");
    assert_eq!(fs::metadata(scope)?.mode() & 0o7777, 0o755);
    assert_eq!(repairs_of(identity)?, 1);
    let response = fixture.upload("k-3", &[b'x'; 10]).await;
    assert!(published(&response), "{response:?}");
    assert_eq!(repairs_of(identity)?, 1);
    Ok(())
}
