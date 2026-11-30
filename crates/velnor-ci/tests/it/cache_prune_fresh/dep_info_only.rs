// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use serde_json::Value;

use super::binary::prune_binary_fixture;
use super::evidence::{dep_info_paths, fingerprint_path};
use super::fixture::{binary_fixture, cargo_command, cargo_command_for};

#[test]
fn dep_info_without_reported_metadata_does_not_retain_binary_unit() {
    let repo = binary_fixture();
    cargo_command(&repo, &["check"]);
    let records = fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let mut invocation: Value =
        serde_json::from_str(records.trim()).unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(invocation["capture_complete"], true);
    let artifact = invocation["artifacts"]
        .as_array_mut()
        .unwrap_or_else(|| unreachable!("missing artifacts"))
        .iter_mut()
        .find(|artifact| {
            artifact["manifest_path"]
                .as_str()
                .is_some_and(|path| path.ends_with("/bin/Cargo.toml"))
                && artifact["target"]["kind"]
                    .as_array()
                    .is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"))
                && artifact["profile"]["test"] == false
        })
        .unwrap_or_else(|| unreachable!("missing binary artifact"));
    let filenames = artifact["filenames"]
        .as_array_mut()
        .unwrap_or_else(|| unreachable!("missing filenames"));
    let metadata = filenames
        .iter_mut()
        .find(|name| {
            name.as_str().is_some_and(|path| {
                Path::new(path)
                    .extension()
                    .is_some_and(|ext| ext == "rmeta")
            })
        })
        .unwrap_or_else(|| unreachable!("missing metadata"));
    let path = metadata
        .as_str()
        .unwrap_or_else(|| unreachable!())
        .to_owned();
    assert!(Path::new(&path).is_file());
    let hash = velnor_ci::cache_prune::artifact_hash(&path)
        .unwrap_or_else(|| unreachable!("metadata hash missing"))
        .to_owned();
    let dep_info = dep_info_paths(&repo, &hash);
    assert!(!dep_info.is_empty());
    assert_eq!(
        velnor_ci::cache_prune::artifact_hash(&dep_info[0].to_string_lossy()),
        Some(hash.as_str())
    );
    assert!(fingerprint_path(&repo, &hash).is_some());
    *metadata = Value::String(dep_info[0].to_string_lossy().into_owned());
    let modified =
        serde_json::to_string(&invocation).unwrap_or_else(|error| unreachable!("{error}"));
    prune_binary_fixture(&repo, &(modified + "\n"));
    assert!(!Path::new(&path).exists());
    assert!(fingerprint_path(&repo, &hash).is_none());
    assert!(dep_info.iter().all(|path| !path.exists()));
    cargo_command_for(&repo, "control-lib", &["check"]);
    assert!(
        super::units(&repo)
            .iter()
            .any(|(package, fresh)| { package.contains("#control-lib@") && *fresh })
    );
}
