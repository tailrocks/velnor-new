// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, OpenOptions};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, SystemTime};

use anyhow::Result;

use crate::native_cache_support::{Store, run, saved};

fn stamp(store: &Store, key: &str, at: SystemTime) -> Result<()> {
    let marker = store.entry(key)?.dir.join("complete");
    fs::set_permissions(&marker, fs::Permissions::from_mode(0o644))?;
    OpenOptions::new()
        .write(true)
        .open(marker)?
        .set_modified(at)?;
    Ok(())
}

#[test]
fn a_prefix_restore_returns_the_entry_saved_last_when_both_markers_share_one_time() -> Result<()> {
    let store = Store::new()?;
    saved(&store, "p-b", "first")?;
    saved(&store, "p-a", "second")?;
    let one_tick = SystemTime::now() - Duration::from_secs(100);
    stamp(&store, "p-b", one_tick)?;
    stamp(&store, "p-a", one_tick)?;
    let restored = run("cache-restore-prefix", &store, &[])?;
    assert!(
        restored
            .ran
            .has_line("hit=[false] matched=[p-a] primary=[p-miss]"),
        "{}",
        restored.ran.stdout
    );
    assert_eq!(
        fs::read_to_string(restored.workspace_file("data/a.txt"))?,
        "second"
    );
    Ok(())
}
