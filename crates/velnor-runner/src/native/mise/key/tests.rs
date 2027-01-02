// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn tools_store_key_does_not_collide_when_bytes_move_between_fields() {
    let lock_holds_the_marker =
        ToolsStoreKey::of("linux-arm64", "2026.11.10", Some(b"X\0present"), None);
    let toolchain_holds_it =
        ToolsStoreKey::of("linux-arm64", "2026.11.10", Some(b"X"), Some(b"absent"));
    let version_borrows = ToolsStoreKey::of("linux-arm64", "2026.11.1", Some(b"0\0"), None);
    let version_whole = ToolsStoreKey::of("linux-arm64", "2026.11.10", Some(b""), None);

    assert_ne!(lock_holds_the_marker, toolchain_holds_it);
    assert_ne!(version_borrows, version_whole);
}

#[test]
fn activation_digest_keeps_document_order_and_key_order() {
    let tools_ab = "[tools]\nnode = \"22.0.0\"\npython = \"3.12.0\"\n";
    let tools_ba = "[tools]\npython = \"3.12.0\"\nnode = \"22.0.0\"\n";
    let array_ab = "[tools]\nnode = [\"20.0.0\", \"22.0.0\"]\n";
    let array_ba = "[tools]\nnode = [\"22.0.0\", \"20.0.0\"]\n";

    assert_ne!(
        ActivationDigest::of(tools_ab),
        ActivationDigest::of(tools_ba)
    );
    assert_ne!(
        ActivationDigest::of(array_ab),
        ActivationDigest::of(array_ba)
    );
    assert_eq!(
        ActivationDigest::of(tools_ab),
        ActivationDigest::of(&tools_ab.replace('\n', "\r\n"))
    );
}

#[test]
fn tools_key_combines_the_store_key_and_the_activation_digest() {
    let store = ToolsStoreKey::of("linux-x64", "2026.11.10", Some(b"lock"), None);
    let other = ToolsStoreKey::of("linux-x64", "2026.11.10", Some(b"lock"), Some(b"rust"));
    let activation = ActivationDigest::of("[tools]\nnode = \"22.0.0\"\n");
    let other_activation = ActivationDigest::of("[tools]\nnode = \"20.0.0\"\n");

    assert_ne!(
        ToolsKey::of(&store, &activation),
        ToolsKey::of(&other, &activation)
    );
    assert_ne!(
        ToolsKey::of(&store, &activation),
        ToolsKey::of(&store, &other_activation)
    );
}
