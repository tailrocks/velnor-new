// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use velnor_model::MisePlatform;

use crate::facts::TestResult;

const RUNNER_KEYS: [&str; 5] = [
    "runner",
    "publish_runner",
    "control_runner",
    "credential_runner",
    "trusted_runner",
];

#[test]
fn every_runner_label_the_config_reference_shows_names_linux_x64() -> TestResult {
    let docs = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../generator/CONFIG.md"),
    )?;
    let shown: Vec<(&str, &str)> = docs
        .lines()
        .filter_map(|line| line.split_once(" = \""))
        .filter(|(key, _)| RUNNER_KEYS.contains(key))
        .filter_map(|(key, rest)| Some((key, rest.split_once('"')?.0)))
        .collect();
    assert!(shown.iter().any(|(key, _)| *key == "publish_runner"));
    for (key, label) in shown {
        assert!(
            MisePlatform::is_linux_x64_pool(label, None),
            "{key} = {label:?}"
        );
    }
    Ok(())
}
