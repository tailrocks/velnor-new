// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::evidence::{dep_info_paths, fingerprint_path};
use super::fixture::{binary_fixture, cargo_command, clippy_command};
use super::*;
use std::path::Path;

struct BinaryEvidence {
    check: String,
    records: String,
    products: Vec<String>,
}
fn read_invocations(repo: &Repo) -> String {
    fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"))
}

fn collect_binary_evidence(repo: &Repo) -> BinaryEvidence {
    cargo_command(repo, &["check"]);
    let mut records = read_invocations(repo);
    cargo_command(repo, &["check"]);
    let check = read_invocations(repo);
    let invocation: Value =
        serde_json::from_str(check.trim()).unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(invocation["capture_complete"], true);
    assert_eq!(invocation["compilations"].as_array().map(Vec::len), Some(0));
    assert!(
        invocation["provenance"].is_object(),
        "missing current proof"
    );
    let proof = invocation["provenance"].to_string();
    assert!(!proof.contains("--locked"));
    assert!(!proof.contains("CARGO_TERM_COLOR"));
    let report = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .arg("report")
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root().join("temp"))
        .env("GITHUB_JOB", "rust")
        .env_remove("GITHUB_TOKEN")
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_STEP_SUMMARY")
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    success(&report);
    let public: Value = serde_json::from_slice(
        &fs::read(repo.root().join("temp/ci-metrics.json"))
            .unwrap_or_else(|error| unreachable!("{error}")),
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    let invocations = public["invocations"]
        .as_array()
        .unwrap_or_else(|| unreachable!("report omitted invocations"));
    assert_eq!(invocations.len(), 1);
    assert!(
        invocations
            .iter()
            .all(|entry| entry.get("provenance").is_none())
    );
    assert!(
        leaf_bin_artifacts(&check)
            .iter()
            .any(|artifact| artifact["fresh"] == true),
        "warm binary artifact missing; recorded packages: {:?}",
        invocation["artifacts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|artifact| (
                artifact["package_id"].as_str().unwrap_or_default(),
                artifact["target"]["kind"].clone(),
                artifact["fresh"].as_bool(),
            ))
            .collect::<Vec<_>>()
    );
    records.push_str(&check);
    let mut products = Vec::new();
    for args in [
        &["check", "--tests"][..],
        &["build"][..],
        &["test", "--no-run"][..],
    ] {
        cargo_command(repo, args);
        let record = read_invocations(repo);
        records.push_str(&record);
        products.push(record);
    }
    BinaryEvidence {
        check,
        records,
        products,
    }
}

fn leaf_bin_artifacts(record: &str) -> Vec<Value> {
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
                .is_some_and(|id| id.contains("/bin#"))
                && artifact["manifest_path"]
                    .as_str()
                    .is_some_and(|path| path.ends_with("/bin/Cargo.toml"))
                && artifact["target"]["kind"]
                    .as_array()
                    .is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"))
        })
        .collect()
}

fn artifact_hashes(artifacts: &[Value]) -> Vec<(String, bool)> {
    artifacts
        .iter()
        .flat_map(|artifact| {
            let test = artifact["profile"]["test"] == true;
            artifact["filenames"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(move |filename| {
                    let filename = filename.as_str()?;
                    Some((
                        velnor_ci::cache_prune::artifact_hash(filename)?.to_owned(),
                        test,
                    ))
                })
        })
        .collect()
}

fn has_extension(filename: &str, extension: &str) -> bool {
    Path::new(filename)
        .extension()
        .is_some_and(|actual| actual.eq_ignore_ascii_case(extension))
}

fn reported_metadata(artifacts: &[Value]) -> Vec<(String, String)> {
    assert_ne!(artifacts.len(), 0, "Cargo reported no binary artifacts");
    let mut metadata = Vec::new();
    for artifact in artifacts {
        let filenames = artifact["filenames"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        assert_ne!(filenames.len(), 0, "Cargo artifact has no filenames");
        assert!(filenames.iter().all(|filename| {
            Path::new(filename)
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| matches!(extension, "rmeta" | "d"))
        }));
        let metadata_names = filenames
            .iter()
            .filter(|filename| has_extension(filename, "rmeta"))
            .collect::<Vec<_>>();
        assert_ne!(
            metadata_names.len(),
            0,
            "Cargo artifact has no metadata output"
        );
        for filename in metadata_names {
            fs::metadata(filename).unwrap_or_else(|error| unreachable!("{error}"));
            metadata.push((
                velnor_ci::cache_prune::artifact_hash(filename)
                    .unwrap_or_else(|| unreachable!("{filename}"))
                    .to_owned(),
                (*filename).to_owned(),
            ));
        }
    }
    metadata
}

fn excluded_hashes(repo: &Repo, products: &[String], kept: &[(String, String)]) -> Vec<String> {
    let test_hashes = artifact_hashes(&leaf_bin_artifacts(&products[0]));
    assert!(test_hashes.iter().any(|(_, test)| *test));
    let test_binaries = artifact_hashes(&leaf_bin_artifacts(&products[2]));
    assert!(!test_binaries.is_empty(), "Cargo reported no test binary");
    assert!(
        repo.root().join("owned-target/debug/bin").is_file(),
        "Cargo did not link the ordinary binary"
    );
    let mut excluded: Vec<_> = test_hashes
        .into_iter()
        .filter(|(_, test)| *test)
        .map(|(hash, _)| hash)
        .collect();
    excluded.extend(test_binaries.into_iter().map(|(hash, _)| hash));
    excluded.retain(|hash| !kept.iter().any(|(kept_hash, _)| kept_hash == hash));
    excluded.sort();
    excluded.dedup();
    assert!(
        excluded.len() >= 2,
        "missing distinct test and linked units: {excluded:?}"
    );
    for (hash, filename) in kept {
        assert!(
            fingerprint_path(repo, hash).is_some(),
            "Cargo metadata unit has no matching fingerprint: {filename}"
        );
    }
    for hash in &excluded {
        assert!(
            fingerprint_path(repo, hash).is_some(),
            "missing fingerprint for {hash}: {:?}",
            fs::read_dir(repo.root().join("owned-target/debug/build/bin"))
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect::<Vec<_>>()
        );
        assert!(
            !dep_info_paths(repo, hash).is_empty(),
            "missing dep-info for {hash}"
        );
    }
    excluded
}

pub(super) fn prune_binary_fixture(repo: &Repo, records: &str) {
    prune_binary_fixture_for_target(repo, records, None);
}

fn prune_binary_fixture_for_target(repo: &Repo, records: &str, target: Option<&str>) {
    let unrelated = "deadbeefdeadbeef";
    repo.write_unstaged(
        &format!("owned-target/debug/build/unrelated/{unrelated}/out/unrelated.d"),
        "stale",
    );
    repo.write_unstaged(
        &format!("owned-target/debug/build/unrelated/{unrelated}/fingerprint/marker"),
        "stale",
    );
    assert!(
        repo.root()
            .join(format!(
                "owned-target/debug/build/unrelated/{unrelated}/out/unrelated.d"
            ))
            .is_file()
    );
    repo.write_unstaged("temp/velnor-invocations.jsonl", records);
    success(&super::helper_with_target(
        repo,
        &["cache", "decide", "--target-dir", "owned-target"],
        target,
    ));
}

fn verify_pruned_products(repo: &Repo, kept: &[(String, String)], excluded: &[String]) {
    let unrelated = "deadbeefdeadbeef";
    for (hash, filename) in kept {
        assert!(
            fingerprint_path(repo, hash).is_some(),
            "missing fingerprint for {hash}"
        );
        assert!(
            Path::new(filename).is_file(),
            "missing reported metadata file {filename}"
        );
    }
    for hash in excluded {
        assert!(
            fingerprint_path(repo, hash).is_none(),
            "unit retained for {hash}"
        );
        assert!(
            dep_info_paths(repo, hash).is_empty(),
            "dep-info retained for {hash}"
        );
    }
    assert!(
        !repo
            .root()
            .join(format!("owned-target/debug/build/unrelated/{unrelated}"))
            .exists()
    );
    assert!(
        !repo.root().join("owned-target/debug/bin").exists(),
        "linked binary was retained"
    );
}

fn verify_binary_freshness(repo: &Repo) {
    cargo_command(repo, &["check"]);
    let unchanged = units(repo);
    let repeated = read_invocations(repo);
    assert!(
        leaf_bin_artifacts(&repeated)
            .iter()
            .any(|artifact| artifact["fresh"] == true
                && artifact["filenames"]
                    .as_array()
                    .is_some_and(|files| files.iter().any(|file| file
                        .as_str()
                        .is_some_and(|name| has_extension(name, "rmeta"))))),
        "binary must stay fresh: {unchanged:?}"
    );
    assert!(
        unchanged
            .iter()
            .any(|(package, fresh)| package.contains("#local-lib@") && *fresh),
        "registry dependency must stay fresh: {unchanged:?}"
    );
}

#[test]
fn binary_check_metadata_remains_fresh() {
    let repo = binary_fixture();
    let evidence = collect_binary_evidence(&repo);
    let kept = reported_metadata(&leaf_bin_artifacts(&evidence.check));
    let excluded = excluded_hashes(&repo, &evidence.products, &kept);
    prune_binary_fixture(&repo, &evidence.records);
    verify_pruned_products(&repo, &kept, &excluded);
    verify_binary_freshness(&repo);
}

#[test]
fn clippy_binary_metadata_remains_fresh() {
    let repo = binary_fixture();
    clippy_command(&repo);
    let initial = read_invocations(&repo);
    let invocation: Value =
        serde_json::from_str(initial.trim()).unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(invocation["capture_complete"], true);
    assert!(
        invocation["provenance"].is_object(),
        "Clippy provenance missing"
    );
    assert!(invocation["argv"].as_array().is_some_and(|args| {
        [
            "--workspace",
            "--all-targets",
            "--locked",
            "local-mode,test-support",
        ]
        .iter()
        .all(|expected| args.iter().any(|arg| arg == expected))
    }));
    let (test_artifacts, ordinary_artifacts): (Vec<_>, Vec<_>) = leaf_bin_artifacts(&initial)
        .into_iter()
        .partition(|artifact| artifact["profile"]["test"] == true);
    let kept = reported_metadata(&ordinary_artifacts);
    let test_metadata = reported_metadata(&test_artifacts);
    let excluded: Vec<_> = test_metadata.iter().map(|(hash, _)| hash.clone()).collect();
    prune_binary_fixture_for_target(&repo, &initial, Some("owned-target"));
    verify_pruned_products(&repo, &kept, &excluded);
    for (_, filename) in test_metadata {
        assert!(!Path::new(&filename).exists());
    }
    clippy_command(&repo);
    let warm = read_invocations(&repo);
    let warm_invocation: Value =
        serde_json::from_str(warm.trim()).unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(warm_invocation["capture_complete"], true);
    let warm_artifacts = leaf_bin_artifacts(&warm);
    assert!(
        warm_artifacts
            .iter()
            .any(|artifact| artifact["profile"]["test"] == false && artifact["fresh"] == true),
        "Cargo did not report the ordinary binary fresh after pruning"
    );
    assert!(
        warm_artifacts
            .iter()
            .any(|artifact| artifact["profile"]["test"] == true && artifact["fresh"] == false),
        "Cargo did not rebuild the pruned test unit"
    );
}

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
