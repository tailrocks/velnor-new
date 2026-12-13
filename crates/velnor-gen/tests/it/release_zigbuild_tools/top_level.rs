// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{BOTH, CARGO_ZIG, TestResult, ZIG, ZIG_ROWS, change, fixture, workflow};
use crate::tool_lock_edit::{append_lock_rows, rekey_lock};
use velnor_gen::{GenerateError, expected_files};

struct Case {
    tool: &'static str,
    base: &'static str,
    pinned: &'static str,
    lock_from: &'static str,
    lock_to: &'static str,
    keys: &'static [&'static str],
}

#[test]
fn a_top_level_key_that_only_ends_in_the_tool_name_is_not_the_tool() -> TestResult {
    let cases = [
        Case {
            tool: "zig",
            base: ZIG,
            pinned: "\"github:acme/zig\" = \"0.17.1\"\n",
            lock_from: "tools.zig",
            lock_to: "tools.\"github:acme/zig\"",
            keys: &["zig", "core:zig"],
        },
        Case {
            tool: "cargo-zigbuild",
            base: CARGO_ZIG,
            pinned: "\"github:acme/cargo-zigbuild\" = \"0.24.1\"\n",
            lock_from: "tools.\"aqua:rust-cross/cargo-zigbuild\"",
            lock_to: "tools.\"github:acme/cargo-zigbuild\"",
            keys: &["aqua:rust-cross/cargo-zigbuild"],
        },
    ];
    let mut accepted = Vec::new();
    for Case {
        tool,
        base,
        pinned,
        lock_from,
        lock_to,
        keys,
    } in cases
    {
        let mut view = fixture(BOTH)?;
        change(&mut view, "mise.toml", base, pinned)?;
        rekey_lock(&mut view, lock_from, lock_to)?;
        match expected_files(&view) {
            Err(GenerateError::ReleaseToolKeyNotAccepted {
                tool: refused,
                keys: named,
                ..
            }) if refused == tool && named == keys => {}
            other => accepted.push(format!("{tool}: {:?}", other.err())),
        }
    }
    assert!(accepted.is_empty(), "{accepted:?}");
    Ok(())
}

#[test]
fn a_lone_core_zig_key_is_the_zig_of_a_release() -> TestResult {
    let mut view = fixture(BOTH)?;
    change(&mut view, "mise.toml", ZIG, "\"core:zig\" = \"0.17.1\"\n")?;
    rekey_lock(&mut view, "tools.zig", "tools.\"core:zig\"")?;
    workflow(&view)?;
    Ok(())
}

#[test]
fn a_stale_locked_row_beside_the_pinned_version_is_accepted() -> TestResult {
    let mut view = fixture(BOTH)?;
    change(
        &mut view,
        "mise.lock",
        "[[tools.zig]]",
        &format!("[[tools.zig]]\nversion = \"0.16.0\"\n\n{ZIG_ROWS}[[tools.zig]]"),
    )?;
    workflow(&view)?;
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
