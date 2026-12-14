// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::fixture::{clippy_command, single_package_fixture};
use super::*;

fn read_invocations(repo: &Repo) -> String {
    fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"))
}

/// The artifacts of the package `solo`, which is the only workspace unit that Cargo builds from
/// the checkout.
fn solo_artifacts(record: &str) -> Vec<Value> {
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
        })
        .collect()
}

#[test]
fn single_package_binary_stays_fresh_after_prune() {
    let repo = single_package_fixture();
    clippy_command(&repo);
    let cold = read_invocations(&repo);
    let invocation: Value =
        serde_json::from_str(cold.trim()).unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(invocation["capture_complete"], true);
    assert!(
        invocation["provenance"].is_object(),
        "provenance missing for a single-package root"
    );
    assert!(
        !solo_artifacts(&cold).is_empty(),
        "Cargo reported no unit of the package"
    );
    repo.write_unstaged("temp/velnor-invocations.jsonl", &cold);
    success(&super::helper_with_target(
        &repo,
        &["cache", "decide", "--target-dir", "owned-target"],
        Some("owned-target"),
    ));
    clippy_command(&repo);
    let warm = read_invocations(&repo);
    let stale: Vec<_> = solo_artifacts(&warm)
        .into_iter()
        .filter(|artifact| artifact["fresh"] != true)
        .map(|artifact| artifact["filenames"].clone())
        .collect();
    assert!(
        stale.is_empty(),
        "units of the package were rebuilt after the cache prune: {stale:?}"
    );
}
