// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{BOTH, CARGO_ZIG, TestResult, ZIG, ZIG_ROWS, change, fixture};
use velnor_gen::{GenerateError, expected_files};

type Case = (&'static str, &'static str, &'static str, Option<(&'static str, String)>);

#[test]
fn every_request_of_a_release_tool_must_be_an_exact_version() -> TestResult {
    let zig_row = "[[tools.zig]]\nversion = \"0.17.1\"";
    let cargo_row = "[[tools.\"aqua:rust-cross/cargo-zigbuild\"]]\nversion = \"0.24.1\"";
    let cases: [Case; 6] = [
        ("zig", ZIG, "zig = \"0.17\"\n", None),
        ("zig", ZIG, "zig = \"latest\"\n", None),
        (
            "zig",
            ZIG,
            "zig = [\"0.17.1\", \"latest\"]\n",
            Some((
                zig_row,
                format!("{zig_row}\nspecifiers = [\"0.17.1\", \"latest\"]"),
            )),
        ),
        (
            "zig",
            ZIG,
            "zig = [\"0.16.0\", \"latest\"]\n",
            Some((
                zig_row,
                format!(
                    "[[tools.zig]]\nversion = \"0.16.0\"\nspecifiers = [\"0.16.0\"]\n\n{ZIG_ROWS}{zig_row}\nspecifiers = [\"latest\"]"
                ),
            )),
        ),
        (
            "cargo-zigbuild",
            CARGO_ZIG,
            "\"aqua:rust-cross/cargo-zigbuild\" = \"0.24\"\n",
            None,
        ),
        (
            "cargo-zigbuild",
            CARGO_ZIG,
            "\"aqua:rust-cross/cargo-zigbuild\" = [\"0.24.1\", \"latest\"]\n",
            Some((
                cargo_row,
                format!("{cargo_row}\nspecifiers = [\"0.24.1\", \"latest\"]"),
            )),
        ),
    ];
    let mut accepted = Vec::new();
    for (tool, from, to, lock) in cases {
        let mut view = fixture(BOTH)?;
        change(&mut view, "mise.toml", from, to)?;
        if let Some((lock_from, lock_to)) = lock {
            change(&mut view, "mise.lock", lock_from, &lock_to)?;
        }
        match expected_files(&view) {
            Err(GenerateError::ReleaseToolVersionNotExact { tool: refused, .. })
                if refused == tool => {}
            other => accepted.push(format!("{tool} {to}: {:?}", other.err())),
        }
    }
    assert!(accepted.is_empty(), "{accepted:?}");
    Ok(())
}
