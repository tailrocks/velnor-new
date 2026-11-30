// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use velnor_ci::telemetry::Invocation;

use super::fixture::{binary_fixture, clippy_workspace};
use super::{Command, fs, success, toolchain_binary};

#[test]
fn nested_workspace_records_retain_both_binary_units() {
    let repo = binary_fixture();
    let manifest = "nested/Cargo.toml";
    repo.write(
        manifest,
        "[workspace]\nmembers = ['first', 'second']\nresolver = '3'\n",
    );
    for package in ["first", "second"] {
        repo.write(
            &format!("nested/{package}/Cargo.toml"),
            &format!("[package]\nname='{package}'\nversion='0.1.0'\nedition='2024'\n"),
        );
        repo.write(&format!("nested/{package}/src/main.rs"), "fn main() {}\n");
    }
    let output = Command::new(toolchain_binary("cargo"))
        .args([
            "generate-lockfile",
            "--offline",
            "--manifest-path",
            manifest,
        ])
        .current_dir(repo.root())
        .env("CARGO_HOME", repo.root().join("cargo-home"))
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    success(&output);
    let locked = |path| fs::read(repo.root().join(path)).unwrap_or_else(|e| unreachable!("{e}"));
    assert_ne!(locked("Cargo.lock"), locked("nested/Cargo.lock"));
    repo.git(&["add", "--all"]);
    velnor_gen::io::write_metadata(repo.root()).unwrap_or_else(|error| unreachable!("{error}"));
    repo.git(&["add", "--all"]);

    clippy_workspace(&repo, Some(manifest));
    let records = fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let invocation: Invocation =
        serde_json::from_str(records.trim()).unwrap_or_else(|error| unreachable!("{error}"));
    assert!(invocation.capture_complete && invocation.rejected == 0);
    assert!(invocation.provenance.is_some());
    let units: Vec<_> = invocation
        .artifacts
        .iter()
        .filter(|artifact| artifact.target.kind == ["bin"] && !artifact.profile.test)
        .flat_map(|artifact| {
            artifact
                .filenames
                .iter()
                .filter(|filename| {
                    Path::new(filename)
                        .extension()
                        .is_some_and(|ext| ext == "rmeta")
                })
                .filter_map(|filename| velnor_ci::cache_prune::artifact_hash(filename))
                .map(move |hash| (artifact.target.name.as_str(), hash))
        })
        .collect();
    assert_eq!(units.len(), 2);
    assert_ne!(units[0].1, units[1].1);
    let target = repo.root().join("owned-target/debug/build");
    let fingerprints: Vec<_> = ["first", "second"]
        .into_iter()
        .map(|package| {
            let (_, hash) = units
                .iter()
                .find(|(name, _)| *name == package)
                .unwrap_or_else(|| unreachable!("grouped binary metadata is missing"));
            target.join(package).join(hash).join("fingerprint")
        })
        .collect();
    assert!(fingerprints.iter().all(|path| path.is_dir()));
    super::binary::prune_binary_fixture(&repo, &records);
    assert!(fingerprints.iter().all(|path| path.is_dir()));
    assert!(!target.join("unrelated/deadbeefdeadbeef").exists());
    clippy_workspace(&repo, Some(manifest));
    let repeated = fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let repeated: Invocation =
        serde_json::from_str(repeated.trim()).unwrap_or_else(|error| unreachable!("{error}"));
    assert!(repeated.capture_complete && repeated.rejected == 0);
    for (name, hash) in units {
        assert!(
            repeated.artifacts.iter().any(|artifact| {
                artifact.target.name == name
                    && !artifact.profile.test
                    && artifact.fresh
                    && artifact.filenames.iter().any(|filename| {
                        velnor_ci::cache_prune::artifact_hash(filename) == Some(hash)
                    })
            }),
            "grouped binary {name} was not fresh with hash {hash}"
        );
    }
}
