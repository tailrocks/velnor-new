// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::fixtures::{direct_excluded_patch_repo, transitive_excluded_patch_repo};
use super::{root_selections, selected, stale_plan_command};

const READS_README: &str = "const README: &str = include_str!(\"../README.md\");\n";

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
fn accounted_readme_selects_only_its_consumers() {
    let repo = direct_excluded_patch_repo("direct-patch-readme", READS_README);
    let output = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "vendor/patched/README.md"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    let selection = selected(&output);
    assert!(
        selection.contains("Cargo.toml: all:most-packages:1\n  app depends-on:patched\n"),
        "{selection}"
    );
    assert!(
        selection.contains("independent/Cargo.toml: none\n"),
        "{selection}"
    );
}

#[test]
fn unaccounted_readme_stays_unknown() {
    let repo = direct_excluded_patch_repo("direct-patch-unread-readme", "");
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
