// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use velnor_ci::tools_local::{Outcome, Verb};

use crate::tools_home_clear::{baked_extras, go, node, stored_tools, write};

#[test]
fn a_restore_replaces_the_baked_proxies_and_leaves_the_cargo_caches() {
    let node = node("tools-home-cargo-baked");
    let stored = node.root.join("stored");
    stored_tools(&stored);
    write(&stored.join(".cargo/registry/saved"), "registry");
    write(&stored.join(".cargo/git/saved"), "git");
    let saved = go(&node, Verb::Save, &stored);
    assert!(matches!(saved, Outcome::Saved { .. }), "{saved:?}");
    let baked = node.root.join("baked");
    baked_extras(&baked);
    write(&baked.join(".cargo/bin/cargo"), "baked");
    write(&baked.join(".cargo/bin/stale"), "stale");
    write(&baked.join(".cargo/registry/keep"), "registry");
    write(&baked.join(".cargo/git/keep"), "git");
    let restored = go(&node, Verb::Restore, &baked);
    assert!(restored.hit(), "{restored:?}");
    assert_eq!(
        fs::read_to_string(baked.join(".cargo/bin/cargo")).unwrap_or_default(),
        "cargo"
    );
    assert!(!baked.join(".cargo/bin/stale").exists());
    assert!(baked.join(".cargo/registry/keep").is_file());
    assert!(baked.join(".cargo/git/keep").is_file());
    assert!(!baked.join(".cargo/registry/saved").exists());
    assert!(!baked.join(".cargo/git/saved").exists());
}
