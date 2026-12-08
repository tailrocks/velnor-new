// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{plan_command, selected, stale_plan_command};
use crate::io::Repo;
use fixtures::{
    direct_excluded_patch_repo, helper_pin, patch_configurations_repo, patch_repo, root_patch_repo,
    record_metadata, stale_patch_consumer_repo, transitive_excluded_patch_repo, transitive_lock,
};

mod fixtures;

fn root_selections(output: &std::process::Output) -> String {
    selected(output)
        .lines()
        .filter(|line| {
            line.split_once(": ")
                .is_some_and(|(_, selection)| {
                    selection == "none" || selection == "some" || selection.starts_with("all:")
                })
        })
        .flat_map(|line| [line, "\n"])
        .collect()
}

fn independent_patch_repo(name: &str) -> Repo {
    let repo = Repo::new(name);
    let helper = helper_pin("0.1.126");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &helper),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"app-a\", \"app-b\", \"patch-a\", \"patch-b\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatch-a = { path = \"patch-a\" }\npatch-b = { path = \"patch-b\" }\n",
        ),
        (
            "app-a/Cargo.toml",
            "[package]\nname = \"app-a\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\npatch-a = \"1.0\"\n",
        ),
        (
            "app-b/Cargo.toml",
            "[package]\nname = \"app-b\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\npatch-b = \"1.0\"\n",
        ),
        (
            "patch-a/Cargo.toml",
            "[package]\nname = \"patch-a\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "patch-b/Cargo.toml",
            "[package]\nname = \"patch-b\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"app-a\"\nversion = \"1.0.0\"\ndependencies = [\"patch-a 1.0.0\"]\n\n[[package]]\nname = \"app-b\"\nversion = \"1.0.0\"\ndependencies = [\"patch-b 1.0.0\"]\n\n[[package]]\nname = \"patch-a\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"patch-b\"\nversion = \"1.0.0\"\n",
        ),
        ("app-a/src/lib.rs", ""),
        ("app-b/src/lib.rs", ""),
        ("patch-a/src/lib.rs", ""),
        ("patch-b/src/lib.rs", ""),
    ]);
    record_metadata(repo)
}

fn nested_patch_repo(name: &str) -> Repo {
    let repo = Repo::new(name);
    let helper = helper_pin("0.1.126");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &helper),
        (
            ".velnor/rust-ci.toml",
            "exclude = [\"vendor/patch/Cargo.toml\"]\nnon_inputs = [\"vendor/patch/notes/**\"]\n",
        ),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"app\"]\nexclude = [\"vendor/patch\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatch-lib = { path = \"vendor/patch\" }\n",
        ),
        (
            "app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\npatch-lib = \"1.0\"\n",
        ),
        (
            "vendor/patch/Cargo.toml",
            "[package]\nname = \"patch-lib\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "vendor/patch/tools/Cargo.toml",
            "[workspace]\nmembers = [\"b\", \"c\"]\nresolver = \"3\"\n",
        ),
        (
            "vendor/patch/tools/b/Cargo.toml",
            "[package]\nname = \"tool-b\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "vendor/patch/tools/c/Cargo.toml",
            "[package]\nname = \"tool-c\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\ndependencies = [\"patch-lib 1.0.0\"]\n\n[[package]]\nname = \"patch-lib\"\nversion = \"1.0.0\"\n",
        ),
        ("vendor/patch/tools/Cargo.lock", "version = 4\n"),
        ("app/src/lib.rs", ""),
        ("vendor/patch/src/lib.rs", ""),
        ("vendor/patch/tools/b/src/lib.rs", ""),
        ("vendor/patch/tools/c/src/lib.rs", ""),
    ]);
    record_metadata(repo)
}

#[test]
fn patch_changes_select_direct_and_transitive_consumers_by_lock_identity() {
    let repo = patch_repo(
        "patch-consumers",
        Some(transitive_lock()),
        &helper_pin("0.1.126"),
    );
    let output = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "patched/src/lib.rs"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    let output = selected(&output);
    assert!(
        output.contains("  app possible-patch-dependency:patched\n"),
        "{output}"
    );
    assert!(output.contains("  direct depends-on:patched\n"), "{output}");
    assert!(!output.contains("  other "), "{output}");
    assert!(!output.contains("  unrelated "), "{output}");
    assert!(
        output.contains("independent/Cargo.toml: none\n"),
        "{output}"
    );
}

#[test]
fn missing_member_in_lock() {
    let lock = "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"patched-dep\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"wrapper\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\ndependencies = [\"patched-dep 1.0.0\"]\n";
    let repo = stale_patch_consumer_repo("missing-member-patch-lock", lock);
    assert_eq!(std::fs::read(repo.root().join("Cargo.lock")).unwrap(), lock.as_bytes());
    let output = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "patched-dep/src/lib.rs"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    let output = selected(&output);
    assert!(
        output.contains("  lib-consumer possible-patch-dependency:patched-dep\n"),
        "{output}"
    );
    assert!(!output.contains("independent "), "{output}");
    assert!(output.contains("independent/Cargo.toml: none\n"), "{output}");
}

#[test]
fn stale_edge_with_intact_identities() {
    let lock = "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"lib-consumer\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"patched-dep\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"wrapper\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\ndependencies = [\"patched-dep 1.0.0\"]\n";
    let repo = stale_patch_consumer_repo("stale-edge-patch-lock", lock);
    assert_eq!(std::fs::read(repo.root().join("Cargo.lock")).unwrap(), lock.as_bytes());
    let output = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "patched-dep/src/lib.rs"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    let output = selected(&output);
    assert!(
        output.contains("  lib-consumer possible-patch-dependency:patched-dep\n"),
        "{output}"
    );
    assert!(!output.contains("independent "), "{output}");
    assert!(output.contains("independent/Cargo.toml: none\n"), "{output}");
}

#[test]
fn independent_patch_targets_select_only_their_own_consumers() {
    let repo = independent_patch_repo("independent-patches");
    let output = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "patch-a/src/lib.rs"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    let output = selected(&output);
    assert!(output.starts_with("Cargo.toml: some\n"), "{output}");
    assert!(output.contains("  app-a "), "{output}");
    assert!(output.contains("  patch-a "), "{output}");
    assert!(!output.contains("  app-b "), "{output}");
    assert!(!output.contains("  patch-b "), "{output}");
}

#[test]
fn patch_seeding_preserves_ownership_for_a_nested_root() {
    let repo = nested_patch_repo("nested-patch-root");
    let output = stale_plan_command(&repo)
        .args([
            "plan",
            "--explain",
            "--changed",
            "vendor/patch/tools/b/src/lib.rs",
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    let output = selected(&output);
    assert!(output.contains("  app "), "{output}");
    assert!(
        output.contains("vendor/patch/tools/Cargo.toml:"),
        "{output}"
    );
    assert!(
        output.contains("  tool-b changed:vendor/patch/tools/b/src/lib.rs\n"),
        "{output}"
    );
    assert!(!output.contains("  tool-c "), "{output}");
    assert!(
        !output.contains("vendor/patch/tools/Cargo.toml: none\n"),
        "{output}"
    );
}

#[test]
fn non_inputs_excluded_file_in_unowned_local_patch_directory_selects_nothing() {
    let repo = nested_patch_repo("non-input-patch");
    repo.write("vendor/patch/notes/README.md", "ignored\n");
    let ignored = stale_plan_command(&repo)
        .args([
            "plan",
            "--explain",
            "--changed",
            "vendor/patch/notes/README.md",
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(ignored.status.success(), "{ignored:?}");
    assert_eq!(
        root_selections(&ignored),
        "Cargo.toml: none\nvendor/patch/tools/Cargo.toml: none\n"
    );
}

#[test]
fn source_file_in_unowned_local_patch_directory_selects_patch_consumers() {
    let repo = nested_patch_repo("non-input-patch");
    let source = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "vendor/patch/src/lib.rs"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(source.status.success(), "{source:?}");
    assert!(
        selected(&source).contains("  app "),
        "{}",
        selected(&source)
    );
}

#[test]
fn missing_or_unparsable_lock_selects_all_members_of_only_the_patched_root() {
    for (name, lock) in [
        ("patch-no-lock", None),
        ("patch-invalid-lock", Some("not a lock")),
    ] {
        let repo = patch_repo(name, lock, &helper_pin("0.1.126"));
        let output = stale_plan_command(&repo)
            .args(["plan", "--explain", "--changed", "patched/src/lib.rs"])
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert!(output.status.success(), "{output:?}");
        let output = selected(&output);
        assert!(
            output.contains("Cargo.toml: all:most-packages:"),
            "{output}"
        );
        assert!(output.contains("  unrelated "), "{output}");
        assert!(
            output.contains("independent/Cargo.toml: none\n"),
            "{output}"
        );
    }
}

#[test]
fn pre_gate_helper_selects_only_the_patched_package_and_direct_workspace_consumer() {
    let repo = patch_repo(
        "patch-old-helper",
        Some(transitive_lock()),
        &helper_pin("0.1.125"),
    );
    let output = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "patched/src/lib.rs"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    let output = selected(&output);
    let selected_members: String = output
        .lines()
        .filter(|line| line.starts_with("  "))
        .flat_map(|line| [line, "\n"])
        .collect();
    assert_eq!(
        selected_members,
        "  direct depends-on:patched\n  patched changed:patched/src/lib.rs\n"
    );
    assert!(
        output.contains("independent/Cargo.toml: none\n"),
        "{output}"
    );
}

#[test]
fn changing_an_unread_file_outside_the_patch_directory_keeps_unknown_path_behavior() {
    let repo = patch_repo(
        "patch-unread-control",
        Some(transitive_lock()),
        &helper_pin("0.1.126"),
    );
    repo.write("scripts/unread.sh", "printf unused\n");
    let output = plan_command(&repo)
        .args(["plan", "--explain", "--changed", "scripts/unread.sh"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: all:unknown-path:scripts/unread.sh\nindependent/Cargo.toml: all:unknown-path:scripts/unread.sh\n"
    );
}

#[test]
fn root_package_patch_seeding_uses_the_normal_ownership_boundary() {
    let repo = root_patch_repo("root-patch-ownership");
    let output = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "unrelated/src/lib.rs"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    let members: String = selected(&output)
        .lines()
        .filter(|line| line.starts_with("  "))
        .flat_map(|line| [line, "\n"])
        .collect();
    assert_eq!(members, "  unrelated changed:unrelated/src/lib.rs\n");
}

#[test]
fn explicitly_non_input_prose_in_an_excluded_transitive_patch_selects_no_root() {
    let repo = transitive_excluded_patch_repo("transitive-patch-prose");
    repo.write(
        ".velnor/rust-ci.toml",
        "exclude = [\"vendor/patched/Cargo.toml\"]\nnon_inputs = [\"vendor/patched/README.md\"]\n",
    );
    let output = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "vendor/patched/README.md"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: none\nindependent/Cargo.toml: none\n"
    );
}

#[test]
fn source_in_an_excluded_transitive_patch_preserves_unknown_path_selection() {
    let repo = transitive_excluded_patch_repo("transitive-patch-source");
    let output = stale_plan_command(&repo)
        .args([
            "plan",
            "--explain",
            "--changed",
            "vendor/patched/src/lib.rs",
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: all:unknown-path:vendor/patched/src/lib.rs\nindependent/Cargo.toml: all:unknown-path:vendor/patched/src/lib.rs\n"
    );
}

#[test]
fn unaccounted_readme_in_an_excluded_direct_patch_preserves_unknown_selection() {
    let repo = direct_excluded_patch_repo("direct-patch-readme");
    let output = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "vendor/patched/README.md"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        root_selections(&output),
        "Cargo.toml: all:unknown-path:vendor/patched/README.md\nindependent/Cargo.toml: all:unknown-path:vendor/patched/README.md\n"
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
        selected(&output),
        "Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\ntools/Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\ntools/vendor/patched/Cargo.toml: all:unknown-path:tools/vendor/patched/checks.json\n"
    );
}
