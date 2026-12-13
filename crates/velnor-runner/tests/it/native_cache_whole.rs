// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use anyhow::Result;

use crate::native_cache_support::{Store, run, saved, seed, unlock_entry};

#[test]
fn incomplete_entry_is_republished() -> Result<()> {
    for member in ["key", "version", "data.tar"] {
        let store = Store::new()?;
        saved(&store, "k-1", "first")?;
        let entry = unlock_entry(&store)?;
        fs::remove_file(entry.join(member))?;
        let again = run("cache-save", &store, &[("script", &seed("second"))])?;
        assert!(again.succeeded(), "{member}: {}", again.ran.stdout);
        assert!(
            !again.ran.has_line("Cache already exists for key k-1"),
            "{member}: {}",
            again.ran.stdout
        );
        assert!(entry.join("data.tar").is_file(), "{member}");
        let restored = run("cache-restore-exact", &store, &[])?;
        assert!(
            restored
                .ran
                .has_line("hit=[true] matched=[k-1] primary=[k-1]"),
            "{member}: {}",
            restored.ran.stdout
        );
        assert_eq!(
            fs::read_to_string(restored.workspace_file("data/a.txt"))?,
            "second",
            "{member}"
        );
    }
    Ok(())
}
