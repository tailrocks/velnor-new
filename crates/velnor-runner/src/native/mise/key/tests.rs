// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

const LOCK: &[u8] = b"lockfile_version = 3\n";
const TOOLCHAIN: &[u8] = b"[toolchain]\nchannel = \"1.100.0\"\n";

fn key(platform: &str, version: &str, toolchain: Option<&[u8]>) -> ToolsKey {
    ToolsKey::of(platform, version, LOCK, toolchain)
}

#[test]
fn tools_key_is_pinned_to_its_formula() {
    let plain = key("linux-arm64", "2026.11.10", None);
    let toolchain = key("linux-arm64", "2026.11.10", Some(TOOLCHAIN));

    assert_eq!(plain.as_str(), "27bc7fa89e50d8e0");
    assert_eq!(toolchain.as_str(), "cc01e0f31383cac9");
}

#[test]
fn tools_key_changes_with_the_mise_version() {
    let moved = key("linux-arm64", "2026.12.0", None);

    assert_eq!(moved.as_str(), "7f2d72d8c5dd55f5");
    assert_ne!(moved, key("linux-arm64", "2026.11.10", None));
}

#[test]
fn tools_key_changes_with_the_platform() {
    let other = key("macos-arm64", "2026.11.10", None);

    assert_eq!(other.as_str(), "371ac06b13ed9bad");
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
