// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{Pending, RunProvenance, fingerprint, parse_command, proof_digest, same_capture};
use std::collections::BTreeMap;

#[test]
fn invocation_fingerprint_binds_exact_arguments_and_environment_without_storing_them() {
    use std::ffi::OsStr;

    for (key, value) in velnor_rust::GENERATED_CARGO_ENV {
        assert!(super::environment::supported_override(
            key,
            OsStr::new(value)
        ));
        assert!(!super::environment::supported_override(
            key,
            OsStr::new("unexpected")
        ));
    }
    for key in ["VELNOR_CARGO_CONFIG", "VELNOR_CARGO_WRAPPER"] {
        assert!(!super::environment::supported_override(
            key,
            OsStr::new("active")
        ));
        assert!(super::environment::supported_override(key, OsStr::new("")));
    }
    let argv = vec![
        "cargo".to_owned(),
        "check".to_owned(),
        "-p".to_owned(),
        "demo".to_owned(),
        "--locked".to_owned(),
    ];
    let env = BTreeMap::from([("RUSTFLAGS".to_owned(), "--cfg hidden=value".to_owned())]);
    let projection = "capture-digest";
    let first = fingerprint(&argv, &env, projection);
    let mut changed = argv.clone();
    changed[3] = "other".to_owned();
    assert_ne!(first, fingerprint(&changed, &env, projection));
    assert_ne!(first, fingerprint(&argv, &env, "changed-capture-digest"));
    assert_ne!(first, fingerprint(&argv, &BTreeMap::new(), projection));
    assert!(!first.contains("hidden"));
    assert!(parse_command(&argv).is_some());
    assert!(parse_command(&argv[..4]).is_none());
}

#[test]
fn schema_and_every_input_digest_contribute_to_revalidation_identity() {
    let mut proof = RunProvenance {
        schema: super::SCHEMA,
        launch_cwd: Some("/checkout".to_owned()),
        digest: String::new(),
        invocation: "a".to_owned(),
        projection: Some("capture-digest".to_owned()),
        cargo_home: Some("/cargo-home".to_owned()),
        mirror: None,
        config: "b".to_owned(),
        lock: "c".to_owned(),
        inventory: "d".to_owned(),
        manifests: vec![("Cargo.toml".to_owned(), "e".to_owned())],
        binary_manifests: Vec::new(),
    };
    proof.digest = proof_digest(&proof);
    let initial = proof.digest.clone();
    let mut moved_home = proof.clone();
    moved_home.cargo_home = Some("/different-home".to_owned());
    assert_ne!(initial, proof_digest(&moved_home));
    proof.lock = "changed".to_owned();
    assert_ne!(initial, proof_digest(&proof));
    let _ = Pending {
        proof,
        files: Vec::new(),
    };
}

#[test]
fn any_boundary_input_change_suppresses_the_proof() {
    let proof = RunProvenance {
        schema: super::SCHEMA,
        launch_cwd: Some("/checkout".to_owned()),
        digest: "proof".to_owned(),
        invocation: "argv-env".to_owned(),
        projection: Some("capture-digest".to_owned()),
        cargo_home: Some("/cargo-home".to_owned()),
        mirror: None,
        config: "supported-config".to_owned(),
        lock: "raw-lock".to_owned(),
        inventory: "inventory".to_owned(),
        manifests: vec![("Cargo.toml".to_owned(), "manifest".to_owned())],
        binary_manifests: Vec::new(),
    };
    let before = Pending {
        proof,
        files: vec![("Cargo.lock".to_owned(), "raw-lock".to_owned())],
    };
    let mut after = before.clone();
    after.proof.config = "changed-config".to_owned();
    assert!(!same_capture(&before, &after));
    after = before.clone();
    after.proof.manifests[0].1 = "changed-manifest".to_owned();
    assert!(!same_capture(&before, &after));
    after = before.clone();
    after.files[0].1 = "changed-lock".to_owned();
    assert!(!same_capture(&before, &after));
    after = before.clone();
    after.proof.projection = Some("changed-capture-digest".to_owned());
    assert!(!same_capture(&before, &after));
    assert!(same_capture(&before, &before));
}

#[test]
fn telemetry_without_provenance_remains_readable() {
    let value = serde_json::json!({
        "argv": ["cargo", "check"], "root": ".", "configuration": "default",
        "started_at": 0, "seconds": 0.0, "log_start": 0, "log_end": 0,
        "compilations": [], "downloads": []
    });
    let invocation: crate::telemetry::Invocation =
        serde_json::from_value(value).unwrap_or_else(|error| unreachable!("{error}"));
    assert!(invocation.provenance.is_none());
}
