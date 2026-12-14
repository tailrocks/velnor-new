// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::evidence::{reported_metadata, unit_hashes};
use super::fixture::{clippy_command, root_single_package_binary_fixture};
use super::*;

fn read_invocations(repo: &Repo) -> String {
    fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"))
}

fn root_solo_binary_artifacts(record: &str) -> Vec<Value> {
    record
        .lines()
        .flat_map(|line| {
            let invocation: Value =
                serde_json::from_str(line).unwrap_or_else(|error| unreachable!("{error}"));
            invocation["artifacts"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter(|artifact| {
            artifact["package_id"]
                .as_str()
                .is_some_and(|id| id.contains("#solo@"))
                && artifact["target"]["kind"]
                    .as_array()
                    .is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"))
        })
        .collect()
}

fn assert_complete_invocation(record: &str) -> Value {
    let invocation: Value =
        serde_json::from_str(record.trim()).unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(invocation["capture_complete"], true);
    assert_eq!(invocation["rejected"], 0);
    invocation
}

fn binary_unit_hashes_by_profile(artifacts: &[Value], stage: &str) -> (Vec<String>, Vec<String>) {
    let ordinary: Vec<_> = artifacts
        .iter()
        .filter(|artifact| artifact["profile"]["test"] == false)
        .cloned()
        .collect();
    let test: Vec<_> = artifacts
        .iter()
        .filter(|artifact| artifact["profile"]["test"] == true)
        .cloned()
        .collect();
    assert!(
        !ordinary.is_empty(),
        "Cargo reported no ordinary binary artifact ({stage})"
    );
    assert!(
        !test.is_empty(),
        "Cargo reported no test binary artifact ({stage})"
    );
    assert_eq!(
        ordinary.len() + test.len(),
        artifacts.len(),
        "unexpected binary profile ({stage}): {artifacts:?}"
    );
    (
        unit_hashes(&reported_metadata(&ordinary)),
        unit_hashes(&reported_metadata(&test)),
    )
}

#[test]
fn single_package_binary_stays_fresh_after_prune() {
    let repo = root_single_package_binary_fixture();
    clippy_command(&repo);
    let cold = read_invocations(&repo);
    let invocation = assert_complete_invocation(&cold);
    assert!(
        invocation["provenance"].is_object(),
        "provenance missing for a single-package root"
    );
    let cold_artifacts = root_solo_binary_artifacts(&cold);
    let expected_hashes = binary_unit_hashes_by_profile(&cold_artifacts, "cold");
    repo.write_unstaged("temp/velnor-invocations.jsonl", &cold);
    success(&super::helper_with_target(
        &repo,
        &["cache", "decide", "--target-dir", "owned-target"],
        Some("owned-target"),
    ));
    clippy_command(&repo);
    let warm = read_invocations(&repo);
    assert_complete_invocation(&warm);
    let warm_artifacts = root_solo_binary_artifacts(&warm);
    assert_eq!(
        binary_unit_hashes_by_profile(&warm_artifacts, "warm"),
        expected_hashes
    );
    let stale: Vec<_> = warm_artifacts
        .into_iter()
        .filter(|artifact| artifact["fresh"] != true)
        .map(|artifact| artifact["filenames"].clone())
        .collect();
    assert!(
        stale.is_empty(),
        "units of the package were rebuilt after the cache prune: {stale:?}"
    );
}
