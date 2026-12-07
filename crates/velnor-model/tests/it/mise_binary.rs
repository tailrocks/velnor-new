// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{MISE_BINARIES, MISE_VERSION, UnknownMiseVersion, mise_binary, sha256_hex};

const PINNED_TABLE_SHA256: &str =
    "24cdb70a45eb0a5129d7fe800c0f11d9dba72e2ad699a7aa04b3cc1153d180d3";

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
fn mise_binary_refuses_an_unknown_version_and_platform() {
    assert_eq!(
        mise_binary("2026.11.9"),
        Err(UnknownMiseVersion("2026.11.9".to_owned()))
    );
    let binary = mise_binary(MISE_VERSION).expect("the default version has a row");
    assert_eq!(binary.sha256_for("linux-arm64"), None);
}
