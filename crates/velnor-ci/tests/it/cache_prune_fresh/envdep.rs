// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use serde_json::Value;

use super::binary::prune_binary_fixture;
use super::evidence::fingerprint_path;
use super::fixture::{SECRET, binary_fixture, cargo_command};

pub(super) fn tree_contains(directory: &Path, needle: &str) -> bool {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .any(|path| {
            if path.is_dir() {
                tree_contains(&path, needle)
            } else {
                fs::read(&path).is_ok_and(|bytes| {
                    bytes
                        .windows(needle.len())
                        .any(|window| window == needle.as_bytes())
                })
            }
        })
}

#[test]
fn a_binary_that_read_a_variable_at_compile_time_leaves_no_value_in_the_saved_target() {
    refuses_the_source(
        &format!("let _ = env!(\"{}\");", SECRET.0),
        None,
        Some(SECRET.1),
    );
}

#[test]
fn a_cargo_configured_clippy_variable_outside_a_clippy_run_leaves_no_value_in_the_saved_target() {
    refuses_the_source(
        "let _ = env!(\"CLIPPY_ARGS\");",
        Some(&format!("[env]\nCLIPPY_ARGS = \"{}\"\n", SECRET.1)),
        Some(SECRET.1),
    );
}

#[test]
fn a_binary_with_cached_diagnostics_is_not_retained() {
    refuses_the_source("let unused = 1;", None, None);
}

#[test]
fn a_cargo_configured_package_lookalike_variable_leaves_no_value_in_the_saved_target() {
    refuses_the_source(
        "let _ = env!(\"CARGO_PKG_TOKEN\");",
        Some(&format!("[env]\nCARGO_PKG_TOKEN = \"{}\"\n", SECRET.1)),
        Some(SECRET.1),
    );
}

fn refuses_the_source(statement: &str, cargo_home_config: Option<&str>, secret: Option<&str>) {
    let repo = binary_fixture();
    if let Some(config) = cargo_home_config {
        repo.write_unstaged("cargo-home/config.toml", config);
    }
    repo.write(
        "bin/src/main.rs",
        &format!("fn main() {{ assert_eq!(local_lib::leaf(), 1); {statement} }}\n"),
    );
    cargo_command(&repo, &["check"]);
    let records = fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let invocation: Value =
        serde_json::from_str(records.trim()).unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(invocation["capture_complete"], true);
    assert!(
        invocation["provenance"].is_object(),
        "the run must be provable so that only the variable refuses retention"
    );
    let hashes: Vec<_> = invocation["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|artifact| {
            artifact["manifest_path"]
                .as_str()
                .is_some_and(|path| path.ends_with("/bin/Cargo.toml"))
                && artifact["profile"]["test"] != true
        })
        .flat_map(|artifact| artifact["filenames"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .filter(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|ext| ext == "rmeta")
        })
        .filter_map(velnor_ci::cache_prune::artifact_hash)
        .map(str::to_owned)
        .collect();
    assert!(!hashes.is_empty(), "Cargo reported no binary metadata");
    for hash in &hashes {
        assert!(fingerprint_path(&repo, hash).is_some());
    }
    if let Some(value) = secret {
        assert!(tree_contains(&repo.root().join("owned-target"), value));
    }
    prune_binary_fixture(&repo, &records);
    for hash in &hashes {
        assert!(fingerprint_path(&repo, hash).is_none(), "unit kept: {hash}");
    }
    if let Some(value) = secret {
        assert!(
            !tree_contains(&repo.root().join("owned-target"), value),
            "the saved target still holds the variable's value"
        );
    }
}
