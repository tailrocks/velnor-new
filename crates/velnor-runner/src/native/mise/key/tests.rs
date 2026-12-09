// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

const LOCK: &[u8] = b"lockfile_version = 3\n";
const TOOLCHAIN: &[u8] = b"[toolchain]\nchannel = \"1.100.0\"\n";

fn key(platform: &str, version: &str, toolchain: Option<&[u8]>) -> ToolsKey {
    ToolsKey::of(platform, version, Some(LOCK), toolchain)
}

#[test]
fn tools_key_is_pinned_to_its_formula() {
    let plain = key("linux-arm64", "2026.11.10", None);
    let toolchain = key("linux-arm64", "2026.11.10", Some(TOOLCHAIN));
    let no_lock = ToolsKey::of("linux-arm64", "2026.11.10", None, None);

    assert_eq!(plain.as_str(), "4fa6563834401d6f");
    assert_eq!(toolchain.as_str(), "8f79cf97f63c0bf5");
    assert_eq!(no_lock.as_str(), "443a16cd17288b4d");
}

#[test]
fn tools_key_changes_with_the_mise_version() {
    let moved = key("linux-arm64", "2026.12.0", None);

    assert_eq!(moved.as_str(), "9710655ff37df9c2");
    assert_ne!(moved, key("linux-arm64", "2026.11.10", None));
}

#[test]
fn tools_key_changes_with_the_platform() {
    let other = key("macos-arm64", "2026.11.10", None);

    assert_eq!(other.as_str(), "50290d17758efb72");
    assert_ne!(other, key("linux-arm64", "2026.11.10", None));
}

#[test]
fn tools_key_changes_with_rust_toolchain_toml() {
    let absent = key("linux-arm64", "2026.11.10", None);
    let empty = key("linux-arm64", "2026.11.10", Some(b""));
    let other = key("linux-arm64", "2026.11.10", Some(b"other"));

    assert_ne!(absent, empty);
    assert_ne!(empty, other);
    assert_ne!(absent, other);
}

#[test]
fn tools_key_tells_a_missing_lock_from_an_empty_one() {
    let missing = ToolsKey::of("linux-arm64", "2026.11.10", None, None);
    let empty = ToolsKey::of("linux-arm64", "2026.11.10", Some(b""), None);

    assert_ne!(missing, empty);
}

#[test]
fn tools_key_does_not_collide_when_bytes_move_between_fields() {
    let lock_holds_the_marker =
        ToolsKey::of("linux-arm64", "2026.11.10", Some(b"X\0present"), None);
    let toolchain_holds_it = ToolsKey::of("linux-arm64", "2026.11.10", Some(b"X"), Some(b"absent"));
    let version_borrows = ToolsKey::of("linux-arm64", "2026.11.1", Some(b"0\0"), None);
    let version_whole = ToolsKey::of("linux-arm64", "2026.11.10", Some(b""), None);

    assert_ne!(lock_holds_the_marker, toolchain_holds_it);
    assert_ne!(version_borrows, version_whole);
}
