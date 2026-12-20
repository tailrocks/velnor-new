// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0


use std::collections::BTreeSet;

use velnor_gen::key_gates;
use velnor_model::helper_gates::HELPER_MINIMUM;
use velnor_model::key_gates::ConfigFile;

const BASELINE: &[(&str, &str)] = &[
    (".velnor/release.toml", "after"),
    (".velnor/release.toml", "binaries"),
    (".velnor/release.toml", "binaries.bin"),
    (".velnor/release.toml", "binaries.package"),
    (".velnor/release.toml", "binaries.platforms"),
    (".velnor/release.toml", "roots"),
    (".velnor/release.toml", "zigbuild_tools_task"),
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
        .filter(|row| row.gate.patch() == HELPER_MINIMUM.patch())
        .map(|row| {
            let file = match row.file {
                ConfigFile::RustCi => ".velnor/rust-ci.toml",
                ConfigFile::Release => ".velnor/release.toml",
            };
            (file.to_owned(), row.key.to_owned())
        })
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
