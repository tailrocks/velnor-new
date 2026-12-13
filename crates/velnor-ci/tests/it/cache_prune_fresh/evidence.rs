// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::Repo;

pub(super) fn fingerprint_path(repo: &Repo, hash: &str) -> Option<PathBuf> {
    fs::read_dir(repo.root().join("owned-target/debug/build/bin"))
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.file_name().is_some_and(|name| name == hash))
        .map(|path| path.join("fingerprint"))
        .filter(|path| path.is_dir())
}

pub(super) fn dep_info_paths(repo: &Repo, hash: &str) -> Vec<PathBuf> {
    let Some(unit) =
        fingerprint_path(repo, hash).and_then(|path| path.parent().map(Path::to_path_buf))
    else {
        return Vec::new();
    };
    fs::read_dir(unit.join("out"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "d"))
        .collect()
}

pub(super) fn leaf_bin_artifacts(record: &str) -> Vec<Value> {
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

pub(super) fn has_extension(filename: &str, extension: &str) -> bool {
    Path::new(filename)
        .extension()
        .is_some_and(|actual| actual.eq_ignore_ascii_case(extension))
}

pub(super) fn reported_metadata(artifacts: &[Value]) -> Vec<(String, String)> {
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

pub(super) fn test_check_artifacts(record: &str) -> Vec<Value> {
    leaf_bin_artifacts(record)
        .into_iter()
        .filter(|artifact| artifact["profile"]["test"] == true)
        .collect()
}

pub(super) fn unit_hashes(metadata: &[(String, String)]) -> Vec<String> {
    let mut hashes: Vec<String> = metadata.iter().map(|(hash, _)| hash.clone()).collect();
    hashes.sort();
    hashes.dedup();
    hashes
}

pub(super) fn assert_test_check_fresh(record: &str, expected: &[String]) {
    let artifacts = test_check_artifacts(record);
    assert!(
        !artifacts.is_empty(),
        "Cargo reported no test-check bin artifact"
    );
    for artifact in &artifacts {
        assert_eq!(
            artifact["fresh"], true,
            "test-check bin unit was rebuilt: {}",
            artifact["filenames"]
        );
    }
    assert_eq!(unit_hashes(&reported_metadata(&artifacts)), expected);
}
