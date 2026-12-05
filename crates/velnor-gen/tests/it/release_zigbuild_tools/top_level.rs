// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{BOTH, CARGO_ZIG, TestResult, ZIG, change, fixture};
use crate::tool_lock_edit::{append_lock_rows, rekey_lock};
use velnor_gen::{GenerateError, expected_files};

#[test]
fn a_top_level_key_that_only_ends_in_the_tool_name_is_not_the_tool() -> TestResult {
    let cases = [
        (
            "zig",
            ZIG,
            "\"github:acme/zig\" = \"0.17.1\"\n",
            "tools.zig",
            "tools.\"github:acme/zig\"",
        ),
        (
            "cargo-zigbuild",
            CARGO_ZIG,
            "\"github:acme/cargo-zigbuild\" = \"0.24.1\"\n",
            "tools.\"aqua:rust-cross/cargo-zigbuild\"",
            "tools.\"github:acme/cargo-zigbuild\"",
        ),
    ];
    let mut accepted = Vec::new();
    for (tool, from, to, lock_from, lock_to) in cases {
        let mut view = fixture(BOTH)?;
        change(&mut view, "mise.toml", from, to)?;
        rekey_lock(&mut view, lock_from, lock_to)?;
        match expected_files(&view) {
            Err(GenerateError::ReleaseToolKeyNotAccepted { tool: refused, .. })
                if refused == tool => {}
            other => accepted.push(format!("{tool}: {:?}", other.err())),
        }
    }
    assert!(accepted.is_empty(), "{accepted:?}");
    Ok(())
}

#[test]
fn two_top_level_keys_naming_one_tool_are_refused() -> TestResult {
    let cases = [
        ("zig", ZIG, "core:zig", "0.17.1"),
        (
            "cargo-zigbuild",
            CARGO_ZIG,
            "github:acme/cargo-zigbuild",
            "0.24.1",
        ),
    ];
    let mut accepted = Vec::new();
    for (tool, base, key, version) in cases {
        let mut view = fixture(BOTH)?;
        change(
            &mut view,
            "mise.toml",
            base,
            &format!("{base}\"{key}\" = \"{version}\"\n"),
        )?;
        append_lock_rows(&mut view, key, version)?;
        match expected_files(&view) {
            Err(GenerateError::ReleaseToolRepeated { tool: refused, .. }) if refused == tool => {}
            other => accepted.push(format!("{tool}: {:?}", other.err())),
        }
    }
    assert!(accepted.is_empty(), "{accepted:?}");
    Ok(())
}
