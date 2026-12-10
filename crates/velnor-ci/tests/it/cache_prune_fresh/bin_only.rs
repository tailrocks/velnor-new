// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use super::fixture::{binary_fixture, clippy_workspace};
use super::{Command, fs, success, toolchain_binary};

const MANIFEST: &str = "nested/Cargo.toml";

fn solo_artifacts(repo: &crate::io::Repo) -> Vec<Value> {
    let records = fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let invocation: Value =
        serde_json::from_str(records.trim()).unwrap_or_else(|error| unreachable!("{error}"));
    invocation["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|artifact| artifact["target"]["name"] == "solo")
        .cloned()
        .collect()
}

/// A bin-only crate without workspace dependencies keeps its check metadata,
/// test-check unit included, through `cache decide`, so the next warm run
/// reports every unit of that crate fresh.
#[test]
fn dependency_free_binary_stays_fresh_after_prune() {
    let repo = binary_fixture();
    repo.write(
        MANIFEST,
        "[workspace]\nmembers = ['solo', 'plain']\nresolver = '3'\n",
    );
    repo.write(
        "nested/plain/Cargo.toml",
        "[package]\nname='plain'\nversion='0.1.0'\nedition='2024'\n",
    );
    repo.write("nested/plain/src/lib.rs", "pub fn plain() {}\n");
    repo.write(
        "nested/solo/Cargo.toml",
        "[package]\nname='solo'\nversion='0.1.0'\nedition='2024'\n",
    );
    repo.write(
        "nested/solo/src/main.rs",
        "fn main() {}\n#[test]\nfn works() {}\n",
    );
    let output = Command::new(toolchain_binary("cargo"))
        .args([
            "generate-lockfile",
            "--offline",
            "--manifest-path",
            MANIFEST,
        ])
        .current_dir(repo.root())
        .env("CARGO_HOME", repo.root().join("cargo-home"))
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    success(&output);
    repo.git(&["add", "--all"]);
    velnor_gen::io::write_metadata(repo.root()).unwrap_or_else(|error| unreachable!("{error}"));
    repo.git(&["add", "--all"]);

    clippy_workspace(&repo, Some(MANIFEST));
    let cold = solo_artifacts(&repo);
    assert!(
        cold.iter().any(|a| a["profile"]["test"] == true)
            && cold.iter().any(|a| a["profile"]["test"] == false),
        "cold run must check both the binary and its test unit"
    );
    let records = fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    super::binary::prune_binary_fixture(&repo, &records);

    clippy_workspace(&repo, Some(MANIFEST));
    let warm = solo_artifacts(&repo);
    assert_eq!(warm.len(), cold.len());
    for artifact in &warm {
        assert_eq!(
            artifact["fresh"], true,
            "solo recompiled after prune: {}",
            artifact["filenames"]
        );
    }
}
