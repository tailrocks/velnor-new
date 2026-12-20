// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use super::evidence::{package_fingerprint_path, reported_metadata};
use super::fixture::{
    LAYOUT_PACKAGE, SECRET, cargo_command_for, clippy_command, layout_binary_fixture,
};
use super::*;

struct Unit {
    target: String,
    test: bool,
    hash: String,
    metadata: PathBuf,
    dep_info: PathBuf,
    fingerprint: PathBuf,
}

fn legacy_units(repo: &Repo, invocation: &mut Value) -> Vec<Unit> {
    let profile = repo.root().join("owned-target/debug");
    let deps = profile.join("deps");
    let fingerprints = profile.join(".fingerprint");
    fs::create_dir_all(&deps).unwrap_or_else(|error| unreachable!("{error}"));
    fs::create_dir_all(&fingerprints).unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(invocation["capture_complete"], true);
    assert_eq!(invocation["rejected"], 0);
    assert!(invocation["provenance"].is_object());
    invocation["artifacts"]
        .as_array_mut()
        .unwrap_or_else(|| unreachable!("missing Cargo artifacts"))
        .iter_mut()
        .map(|artifact| {
            assert_eq!(artifact["fresh"], false);
            assert!(
                artifact["package_id"]
                    .as_str()
                    .is_some_and(|id| id.ends_with(&format!("#{LAYOUT_PACKAGE}@0.1.0")))
            );
            assert_eq!(artifact["target"]["kind"], serde_json::json!(["bin"]));
            let target = artifact["target"]["name"]
                .as_str()
                .unwrap_or_else(|| unreachable!("missing target name"))
                .to_owned();
            let test = artifact["profile"]["test"] == true;
            let metadata = reported_metadata(std::slice::from_ref(artifact));
            let [(hash, filename)] = metadata.as_slice() else {
                unreachable!("expected one metadata file for {target}: {metadata:?}");
            };
            let metadata = PathBuf::from(filename);
            let fingerprint = fingerprints.join(format!("{LAYOUT_PACKAGE}-{hash}"));
            let actual = package_fingerprint_path(repo, LAYOUT_PACKAGE, hash)
                .unwrap_or_else(|| unreachable!("no fingerprint for {target} {hash}"));
            if actual == fingerprint {
                assert_eq!(metadata.parent(), Some(deps.as_path()));
            } else {
                let unit = actual.parent().unwrap_or_else(|| unreachable!());
                let out = unit.join("out");
                assert_eq!(metadata.parent(), Some(out.as_path()));
                for entry in fs::read_dir(&out).unwrap_or_else(|error| unreachable!("{error}")) {
                    let entry = entry.unwrap_or_else(|error| unreachable!("{error}"));
                    fs::rename(entry.path(), deps.join(entry.file_name()))
                        .unwrap_or_else(|error| unreachable!("{error}"));
                }
                fs::rename(&actual, &fingerprint).unwrap_or_else(|error| unreachable!("{error}"));
                fs::remove_dir(&out).unwrap_or_else(|error| unreachable!("{error}"));
                fs::remove_dir(unit).unwrap_or_else(|error| unreachable!("{error}"));
                assert!(!unit.exists());
            }
            let filenames = artifact["filenames"]
                .as_array_mut()
                .unwrap_or_else(|| unreachable!());
            for filename in filenames {
                let old = PathBuf::from(filename.as_str().unwrap_or_else(|| unreachable!()));
                let new = deps.join(old.file_name().unwrap_or_else(|| unreachable!()));
                assert!(new.is_file());
                *filename =
                    Value::String(new.to_str().unwrap_or_else(|| unreachable!()).to_owned());
            }
            let unit = Unit {
                target: target.clone(),
                test,
                hash: hash.clone(),
                metadata: deps.join(metadata.file_name().unwrap_or_else(|| unreachable!())),
                dep_info: deps.join(format!("{}-{hash}.d", target.replace('-', "_"))),
                fingerprint,
            };
            assert_kept(&unit);
            unit
        })
        .collect()
}

fn invocation(repo: &Repo) -> Value {
    serde_json::from_slice(
        &fs::read(repo.root().join("temp/velnor-invocations.jsonl"))
            .unwrap_or_else(|error| unreachable!("{error}")),
    )
    .unwrap_or_else(|error| unreachable!("{error}"))
}

fn prune(repo: &Repo, invocation: &Value) {
    repo.write_unstaged("temp/velnor-invocations.jsonl", &format!("{invocation}\n"));
    let output = helper_with_target(
        repo,
        &["cache", "decide", "--target-dir", "owned-target"],
        Some("owned-target"),
    );
    success(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("this run's dependency units"));
}

fn assert_kept(unit: &Unit) {
    assert!(
        unit.metadata.is_file(),
        "missing metadata for {}: {}",
        unit.target,
        unit.metadata.display()
    );
    assert!(
        unit.dep_info.is_file(),
        "missing dep-info for {}",
        unit.target
    );
    assert!(
        unit.fingerprint.is_dir(),
        "missing fingerprint for {}",
        unit.target
    );
}

fn assert_pruned(unit: &Unit) {
    assert!(
        !unit.metadata.exists(),
        "retained metadata for {}",
        unit.target
    );
    assert!(
        !unit.dep_info.exists(),
        "retained dep-info for {}",
        unit.target
    );
    assert!(
        !unit.fingerprint.exists(),
        "retained fingerprint for {}",
        unit.target
    );
}

fn unit_named<'a>(units: &'a [Unit], name: &str) -> &'a Unit {
    units
        .iter()
        .find(|unit| unit.target == name)
        .unwrap_or_else(|| unreachable!("missing unit for {name}"))
}

#[test]
fn legacy_clippy_keeps_ordinary_and_test_check_binary_metadata() {
    let repo = layout_binary_fixture(&[("clean-tool", "fn main() {}\n")]);
    clippy_command(&repo);
    let mut invocation = invocation(&repo);
    let units = legacy_units(&repo, &mut invocation);
    assert_eq!(units.len(), 2);
    assert!(units.iter().any(|unit| unit.test));
    assert!(units.iter().any(|unit| !unit.test));
    assert_ne!(units[0].hash, units[1].hash);
    let ordinary = units
        .iter()
        .find(|unit| !unit.test)
        .unwrap_or_else(|| unreachable!());
    fs::write(
        ordinary.fingerprint.join("output-benign"),
        "{\"$message_type\":\"unused_extern\",\"unused_extern_names\":[]}\n",
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    prune(&repo, &invocation);
    for unit in &units {
        assert_kept(unit);
    }
}

#[test]
fn legacy_binary_metadata_requires_public_dep_info_and_its_exact_readable_fingerprint() {
    let repo = layout_binary_fixture(&[
        ("clean-tool", "fn main() {}\n"),
        ("diagnostic-tool", "fn main() { let unused = 1; }\n"),
        (
            "env-tool",
            &format!("fn main() {{ let _ = env!(\"{}\"); }}\n", SECRET.0),
        ),
        ("missing-tool", "fn main() {}\n"),
        ("unreadable-tool", "fn main() {}\n"),
    ]);
    cargo_command_for(&repo, LAYOUT_PACKAGE, &["check"]);
    let mut invocation = invocation(&repo);
    let units = legacy_units(&repo, &mut invocation);
    assert_eq!(units.len(), 5);
    assert!(units.iter().all(|unit| !unit.test));
    let diagnostic = unit_named(&units, "diagnostic-tool");
    assert!(
        fs::read_dir(&diagnostic.fingerprint)
            .unwrap_or_else(|error| unreachable!("{error}"))
            .any(|entry| {
                let entry = entry.unwrap_or_else(|error| unreachable!("{error}"));
                entry.file_name().to_string_lossy().starts_with("output-")
                    && fs::read_to_string(entry.path())
                        .is_ok_and(|text| text.contains(r#""$message_type":"diagnostic""#))
            })
    );
    let env = unit_named(&units, "env-tool");
    assert!(
        fs::read_to_string(&env.dep_info)
            .unwrap_or_else(|error| unreachable!("{error}"))
            .contains(&format!("# env-dep:{}={}", SECRET.0, SECRET.1))
    );
    let missing = unit_named(&units, "missing-tool");
    fs::remove_dir_all(&missing.fingerprint).unwrap_or_else(|error| unreachable!("{error}"));
    let unreadable = unit_named(&units, "unreadable-tool");
    fs::create_dir(unreadable.fingerprint.join("output-unreadable"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let profile = repo.root().join("owned-target/debug");
    for unit in &units {
        fs::create_dir(
            profile
                .join(".fingerprint")
                .join(format!("{}-{}", unit.target, unit.hash)),
        )
        .unwrap_or_else(|error| unreachable!("{error}"));
    }
    let wrong_hash = profile
        .join(".fingerprint")
        .join(format!("{LAYOUT_PACKAGE}-deadbeefdeadbeef"));
    fs::create_dir(wrong_hash).unwrap_or_else(|error| unreachable!("{error}"));
    fs::create_dir(profile.join("fingerprint")).unwrap_or_else(|error| unreachable!("{error}"));

    prune(&repo, &invocation);

    for name in [
        "diagnostic-tool",
        "env-tool",
        "missing-tool",
        "unreadable-tool",
    ] {
        assert_pruned(unit_named(&units, name));
    }
    assert_kept(unit_named(&units, "clean-tool"));
    assert!(!super::envdep::tree_contains(
        &repo.root().join("owned-target"),
        SECRET.1
    ));
}
