// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::fixtures::{
    helper_pin, nested_patch_configurations_repo, patch_configurations_repo, record_metadata,
};
use super::{root_selections, stale_plan_command};
use crate::io::Repo;

#[test]
fn configured_check_under_claimed_package_triggers_every_root() {
    let repo = Repo::new("configured-check-under-claimed-package");
    let pin = helper_pin("0.1.128");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &pin),
        (
            ".velnor/rust-ci.toml",
            "[[check_configurations]]\nroot = \".\"\nconfigurations = \"consumer/tests/checks.json\"\n",
        ),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"consumer\"]\nresolver = \"3\"\n",
        ),
        (
            "consumer/Cargo.toml",
            "[package]\nname = \"consumer\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("consumer/src/lib.rs", ""),
        ("consumer/tests/checks.json", "[]\n"),
        ("Cargo.lock", "version = 4\n"),
    ]);
    let repo = record_metadata(repo);
    let output = stale_plan_command(&repo)
        .args([
            "plan",
            "--explain",
            "--changed",
            "consumer/tests/checks.json",
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: all:unknown-path:consumer/tests/checks.json\n"
    );
}

fn unread(output: &str) -> Vec<&str> {
    output
        .lines()
        .filter(|line| line.starts_with("unread package:") || line.starts_with("  "))
        .collect()
}

#[test]
fn configured_check_keeps_package_reachability_bookkeeping() {
    let pin = helper_pin("0.1.128");
    let make_repo = |name: &str, configured: bool| {
        let repo = Repo::new(name);
        let configuration = if configured {
            "[[check_configurations]]\nroot = \".\"\nconfigurations = \"consumer/tests/checks.json\"\n"
        } else {
            ""
        };
        repo.write_all(&[
            ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
            (".velnor/rust-ci.lock", &pin),
            (".velnor/rust-ci.toml", configuration),
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"consumer\"]\nresolver = \"3\"\n",
            ),
            (
                "consumer/Cargo.toml",
                "[package]\nname = \"consumer\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
            ),
            ("consumer/src/lib.rs", ""),
            ("consumer/tests/checks.json", "[]\n"),
            ("Cargo.lock", "version = 4\n"),
        ]);
        record_metadata(repo)
    };
    let explain = |repo: &Repo| {
        let output = stale_plan_command(repo)
            .args([
                "plan",
                "--explain",
                "--changed",
                "consumer/tests/checks.json",
            ])
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap_or_else(|e| unreachable!("{e}"))
    };
    let configured = explain(&make_repo("configured-check-reachability", true));
    let unconfigured = explain(&make_repo("unconfigured-check-reachability", false));
    assert!(configured.contains("all:unknown-path:consumer/tests/checks.json"));
    assert_eq!(unread(&configured), unread(&unconfigured));
}

#[test]
fn configured_root_manifest_version_only_change_triggers_unknown_path() {
    let repo = Repo::new("configured-root-manifest-version-only");
    let pin = helper_pin("0.1.128");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &pin),
        (
            ".velnor/rust-ci.toml",
            "[[check_configurations]]\nroot = \".\"\nconfigurations = \"Cargo.toml\"\n",
        ),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"consumer\"]\nresolver = \"3\"\n\n[workspace.dependencies]\nserde = \"1.0.0\"\n",
        ),
        (
            "consumer/Cargo.toml",
            "[package]\nname = \"consumer\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\nserde.workspace = true\n",
        ),
        ("consumer/src/lib.rs", ""),
        ("Cargo.lock", "version = 4\n"),
    ]);
    repo.commit();
    repo.write_all(&[("Cargo.toml", "[workspace]\nmembers = [\"consumer\"]\nresolver = \"3\"\n\n[workspace.dependencies]\nserde = \"1.0.1\"\n")]);
    repo.write_all(&[(
        "Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.1\"\n",
    )]);
    let repo = record_metadata(repo);
    let output = stale_plan_command(&repo)
        .args([
            "plan",
            "--explain",
            "--changed",
            "Cargo.toml",
            "--changed",
            "Cargo.lock",
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: all:unknown-path:Cargo.toml\n"
    );
}

#[test]
fn configured_cargo_lock_check_triggers_unknown_path() {
    let repo = Repo::new("configured-check-cargo-lock");
    let pin = helper_pin("0.1.128");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &pin),
        (
            ".velnor/rust-ci.toml",
            "[[check_configurations]]\nroot = \".\"\nconfigurations = \"Cargo.lock\"\n",
        ),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"consumer\"]\nresolver = \"3\"\n",
        ),
        (
            "consumer/Cargo.toml",
            "[package]\nname = \"consumer\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("consumer/src/lib.rs", ""),
        ("Cargo.lock", "version = 4\n"),
    ]);
    let repo = record_metadata(repo);
    let output = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "Cargo.lock"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: all:unknown-path:Cargo.lock\n"
    );
}

#[test]
fn unconfigured_cargo_lock_keeps_lock_selection() {
    let repo = Repo::new("unconfigured-check-cargo-lock");
    let pin = helper_pin("0.1.128");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &pin),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"consumer\"]\nresolver = \"3\"\n",
        ),
        (
            "consumer/Cargo.toml",
            "[package]\nname = \"consumer\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("consumer/src/lib.rs", ""),
        ("Cargo.lock", "version = 4\n"),
    ]);
    let repo = record_metadata(repo);
    let output = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "Cargo.lock"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: all:workspace-manifest\n"
    );
}

#[test]
fn patch_placement_preserves_another_roots_configured_check_trigger() {
    let repo = patch_configurations_repo("patch-check-configurations");
    let output = stale_plan_command(&repo)
        .args([
            "plan",
            "--explain",
            "--changed",
            "tools/vendor/patched/checks.json",
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\ntools/Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\ntools/vendor/patched/Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\n"
    );
}

#[test]
fn nested_patch_root_preserves_another_roots_configured_check_trigger() {
    let repo = nested_patch_configurations_repo("nested-patch-check-configurations");
    let output = stale_plan_command(&repo)
        .args([
            "plan",
            "--explain",
            "--changed",
            "tools/vendor/patched/checks.json",
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\ntools/Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\ntools/vendor/patched/nested/Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\n"
    );
}
