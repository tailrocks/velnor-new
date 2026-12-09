// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! The rows that start at `HELPER_MINIMUM` are a closed set.
//!
//! The floor is the first release the table knows, so a row there says no released key gate
//! applies. A new key must name the release that first parses it, or the next unreleased one,
//! never the floor. This list is the baseline as it stood at 0.1.81; an edit to it is a reviewed
//! decision, because it is the only place a floor row can be added on purpose.

use std::collections::BTreeSet;

use velnor_gen::{HELPER_MINIMUM, key_gates};

/// `(config file, key)` for every row at the floor, as the table stood at 0.1.81.
const BASELINE: &[(&str, &str)] = &[
    (".velnor/release.toml", "after"),
    (".velnor/release.toml", "binaries"),
    (".velnor/release.toml", "binaries.bin"),
    (".velnor/release.toml", "binaries.package"),
    (".velnor/release.toml", "binaries.platforms"),
    (".velnor/release.toml", "roots"),
    (".velnor/rust-ci.toml", "cache_check_blocks"),
    (".velnor/rust-ci.toml", "ci_debuginfo"),
    (".velnor/rust-ci.toml", "default_branch"),
    (".velnor/rust-ci.toml", "default_ignores"),
    (".velnor/rust-ci.toml", "exclude"),
    (".velnor/rust-ci.toml", "full_run"),
    (".velnor/rust-ci.toml", "helper"),
    (".velnor/rust-ci.toml", "helper.path"),
    (".velnor/rust-ci.toml", "inputs"),
    (".velnor/rust-ci.toml", "inputs.glob"),
    (".velnor/rust-ci.toml", "inputs.packages"),
    (".velnor/rust-ci.toml", "nextest_harnesses"),
    (".velnor/rust-ci.toml", "non_inputs"),
    (".velnor/rust-ci.toml", "on_main"),
    (".velnor/rust-ci.toml", "required_check"),
    (".velnor/rust-ci.toml", "runner"),
    (".velnor/rust-ci.toml", "shape"),
    (".velnor/rust-ci.toml", "skip_draft_pull_requests"),
    (".velnor/rust-ci.toml", "timeout_minutes"),
];

#[test]
fn rows_at_the_baseline_are_exactly_the_keys_velnor_ci_0_1_81_parsed() {
    let actual: BTreeSet<(String, String)> = key_gates()
        .filter(|row| row.first == HELPER_MINIMUM)
        .map(|row| (row.file.path().as_str().to_owned(), row.key.to_owned()))
        .collect();
    let frozen: BTreeSet<(String, String)> = BASELINE
        .iter()
        .map(|(file, key)| ((*file).to_owned(), (*key).to_owned()))
        .collect();
    assert_eq!(
        actual, frozen,
        "a row at HELPER_MINIMUM is a key no released velnor-ci gates; give a new key the release that first parses it"
    );
}
