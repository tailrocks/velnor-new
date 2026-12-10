// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::super::slot;
use super::{CARGO, RUSTC, RUSTUP, node};
use crate::tools_local::Outcome;

const STAGED: &str = velnor_model::TOOLS_STAGE_DIR;

const KEY: &str = "proxies";

fn staged(node: &super::Node, name: &str) -> std::path::PathBuf {
    node.temp.join(STAGED).join(name)
}

fn mode(path: &std::path::Path) -> u32 {
    fs::metadata(path)
        .expect("stat the file")
        .permissions()
        .mode()
        & 0o7777
}

#[test]
fn a_restore_brings_back_the_cargo_proxies() {
    let node = node("proxies-back");
    let home = node.root.join("home");
    fs::set_permissions(home.join(RUSTUP), fs::Permissions::from_mode(0o755)).expect("chmod");
    fs::set_permissions(home.join(CARGO), fs::Permissions::from_mode(0o644)).expect("chmod");
    let saved = node.save(KEY, false, |_| {});
    assert!(matches!(saved, Outcome::Saved { .. }), "{saved:?}");
    let restored = node.restore(KEY, |_| {});
    assert!(restored.hit(), "{restored:?}");
    let fresh = node.root.join("fresh");
    assert!(
        !fresh.join(".cargo").exists(),
        "the proxies were restored under HOME, where PATH finds them before the check"
    );
    assert_eq!(
        fs::read_to_string(staged(&node, "rustup")).expect("rustup"),
        "rustup"
    );
    assert_eq!(
        fs::read_to_string(staged(&node, "cargo")).expect("cargo"),
        "cargo"
    );
    assert_eq!(mode(&staged(&node, "rustup")), 0o755);
    assert_eq!(mode(&staged(&node, "cargo")), 0o644);
}

#[test]
fn an_entry_saved_before_the_proxies_were_stored_is_a_miss_and_the_next_save_rebuilds_it() {
    let node = node("proxies-old-entry");
    let saved = node.save(KEY, false, |_| {});
    assert!(matches!(saved, Outcome::Saved { .. }), "{saved:?}");
    fs::remove_dir_all(node.entry(KEY).join(slot(".cargo/bin"))).expect("age the entry");
    let marker = node.root.join("fresh").join(RUSTC);
    fs::create_dir_all(marker.parent().expect("a parent")).expect("create the baked tool");
    fs::write(&marker, "baked").expect("write the baked tool");
    let missed = node.restore(KEY, |_| {});
    assert_eq!(missed, Outcome::Miss);
    assert_eq!(fs::read_to_string(&marker).expect("baked"), "baked");
    let healed = node.save(KEY, false, |_| {});
    assert!(matches!(healed, Outcome::Healed { .. }), "{healed:?}");
    let restored = node.restore(KEY, |_| {});
    assert!(restored.hit(), "{restored:?}");
    let fresh = node.root.join("fresh");
    assert_eq!(
        fs::read_to_string(staged(&node, "cargo")).expect("cargo"),
        "cargo"
    );
    assert_eq!(
        fs::read_to_string(fresh.join(RUSTC)).expect("rustc"),
        "rustc"
    );
}

#[test]
fn a_save_from_a_home_without_the_proxies_publishes_no_entry() {
    let node = node("proxies-missing");
    fs::remove_dir_all(node.root.join("home/.cargo")).expect("remove the proxies");
    let failed = node.save(KEY, false, |_| {});
    assert!(matches!(failed, Outcome::Failed(_)), "{failed:?}");
    assert_eq!(node.listed(), Vec::<String>::new());
    assert_eq!(node.restore(KEY, |_| {}), Outcome::Miss);
}

#[test]
fn a_failed_replacing_save_leaves_the_good_entry_in_place() {
    let node = node("proxies-good-entry");
    let saved = node.save(KEY, false, |_| {});
    assert!(matches!(saved, Outcome::Saved { .. }), "{saved:?}");
    fs::remove_dir_all(node.root.join("home/.cargo")).expect("remove the proxies");
    let failed = node.save(KEY, true, |_| {});
    assert!(matches!(failed, Outcome::Failed(_)), "{failed:?}");
    assert_eq!(node.listed(), [KEY]);
    let restored = node.restore(KEY, |_| {});
    assert!(restored.hit(), "{restored:?}");
    assert_eq!(
        fs::read_to_string(staged(&node, "cargo")).expect("cargo"),
        "cargo"
    );
}
