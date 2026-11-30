// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[test]
fn managed_mirror_named_binary_metadata_remains_fresh_after_restore() {
    let repo = binary_fixture();
    let mirror = super::fixture::managed_mirror(&repo);
    super::fixture::managed_named_check(&repo, &mirror);
    super::fixture::managed_named_check(&repo, &mirror);
    let warm = read_invocations(&repo);
    let invocation: Value =
        serde_json::from_str(warm.trim()).unwrap_or_else(|error| unreachable!("{error}"));
    assert!(
        invocation["provenance"].is_object(),
        "managed named check must produce audit provenance"
    );
    let kept = reported_metadata(&leaf_bin_artifacts(&warm));
    assert!(
        leaf_bin_artifacts(&warm)
            .iter()
            .any(|artifact| artifact["fresh"] == true)
    );
    prune_binary_fixture(&repo, &warm);
    for (hash, filename) in &kept {
        assert!(
            fingerprint_path(&repo, hash).is_some(),
            "managed binary fingerprint was pruned: {hash}"
        );
        assert!(
            Path::new(filename).is_file(),
            "managed binary metadata was pruned"
        );
    }
    success(&helper_with_target(
        &repo,
        &["inputs", "restore"],
        Some("owned-target"),
    ));
    super::fixture::managed_named_check(&repo, &mirror);
    let repeated = read_invocations(&repo);
    let artifacts = leaf_bin_artifacts(&repeated);
    let after = reported_metadata(&artifacts);
    assert!(
        kept.iter()
            .all(|(hash, _)| after.iter().any(|(other, _)| other == hash))
    );
    assert!(
        artifacts.iter().any(|artifact| artifact["fresh"] == true),
        "managed binary metadata must remain fresh after restore"
    );
    let unchanged = units(&repo);
    for name in ["#local-lib@", "#control-lib@", "#probe@"] {
        assert!(
            unchanged
                .iter()
                .any(|(package, fresh)| package.contains(name) && *fresh),
            "dependency must remain fresh: {name}"
        );
    }
}
