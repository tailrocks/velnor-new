// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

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
