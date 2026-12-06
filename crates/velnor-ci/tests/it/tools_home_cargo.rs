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
    assert!(
        !baked.join(".cargo/bin").exists(),
        "the restore wrote the proxies where PATH finds them before the check"
    );
    let staged = node.root.join("temp").join(velnor_model::TOOLS_STAGE_DIR);
    assert_eq!(
        fs::read_to_string(staged.join("cargo")).unwrap_or_default(),
        "cargo"
    );
    assert!(!staged.join("stale").exists());
    assert!(baked.join(".cargo/registry/keep").is_file());
    assert!(baked.join(".cargo/git/keep").is_file());
    assert!(!baked.join(".cargo/registry/saved").exists());
    assert!(!baked.join(".cargo/git/saved").exists());
}

#[test]
fn a_save_never_copies_through_a_symlinked_parent() {
    let node = node("tools-home-cargo-save-link");
    let stored = node.root.join("stored");
    stored_tools(&stored);
    let outside = node.root.join("outside");
    fs::create_dir_all(&outside).unwrap_or_else(|e| unreachable!("{e}"));
    fs::rename(stored.join(".cargo"), outside.join(".cargo"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    std::os::unix::fs::symlink(outside.join(".cargo"), stored.join(".cargo"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let saved = go(&node, Verb::Save, &stored);
    assert!(matches!(saved, Outcome::Failed(_)), "{saved:?}");
    let baked = node.root.join("baked");
    assert_eq!(go(&node, Verb::Restore, &baked), Outcome::Miss);
}
