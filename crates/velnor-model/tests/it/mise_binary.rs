// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{MISE_BINARIES, MISE_VERSION, UnknownMiseVersion, mise_binary, sha256_hex};

const PINNED_TABLE_SHA256: &str =
    "9d372521bd1ef0644ab8dfe39e33a948339335399c7c4f0b898c47cf37fc387d";

#[test]
fn mise_binary_table_is_pinned() {
    let text: String = MISE_BINARIES
        .iter()
        .flat_map(|binary| {
            binary
                .sha256
                .iter()
                .map(move |(platform, digest)| format!("{} {platform} {digest}\n", binary.version))
        })
        .collect();
    let computed = sha256_hex(text.as_bytes());
    assert_eq!(
        computed, PINNED_TABLE_SHA256,
        "MISE_BINARIES changed; update PINNED_TABLE_SHA256 in this file in the same change (computed {computed})"
    );
}

#[test]
fn mise_binary_finds_the_default_version() {
    let binary = mise_binary(MISE_VERSION).expect("the default version has a row");
    assert_eq!(
        binary.sha256_for("Linux-ARM64"),
        Some("86ef275d541c5243cd20b1c0fcd16810e5f3601113d8db09278d0608617a3833")
    );
    assert_eq!(
        binary.sha256_for("Linux-X64"),
        Some("b603a4f48563fc379a794d9ea2cf9f709ed276c9141068604cb0c59fa3e674a9")
    );
    assert_eq!(
        binary.sha256_for("macOS-X64"),
        Some("7eab8054d301b75dcbd93440ff184bee6864d95799cfdc4a00ce858313b68783")
    );
}

#[test]
fn mise_binary_registers_the_verified_2026_12_5_binaries() {
    let binary = mise_binary("2026.12.5").expect("2026.12.5 has a row");
    assert_eq!(
        binary.sha256_for("Linux-ARM64"),
        Some("6a229559d0f862ab0d336bea6878fe969b4833c3ee334506fb1c9b20c65365c6")
    );
    assert_eq!(
        binary.sha256_for("Linux-X64"),
        Some("144e9d71401f86e975375a1b466e8ee419f2e0c3f7a5d5d217e436545e1cc624")
    );
    assert_eq!(
        binary.sha256_for("macOS-ARM64"),
        Some("77e95271456565d59bd4139a1f8a685ff6edce658e65255c96c2c5d17db4ca03")
    );
    assert_eq!(
        binary.sha256_for("macOS-X64"),
        Some("582f71aeba34add163cb8be19e62bc5400ce9cf41ce4b12bee6fec106ebba4e2")
    );
}

#[test]
fn mise_binary_refuses_an_unknown_version_and_platform() {
    assert_eq!(
        mise_binary("2026.11.9"),
        Err(UnknownMiseVersion("2026.11.9".to_owned()))
    );
    let binary = mise_binary(MISE_VERSION).expect("the default version has a row");
    assert_eq!(binary.sha256_for("linux-arm64"), None);
}
