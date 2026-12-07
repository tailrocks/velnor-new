// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{plan_command, selected};
use crate::io::Repo;

#[test]
fn a_patch_at_the_repository_root_leaves_unknown_paths_global() {
    patch_root_leaves_unknown_paths_global("");
}

#[test]
fn a_patch_at_a_nested_workspace_root_leaves_unknown_paths_global() {
    patch_root_leaves_unknown_paths_global("nested/");
}

fn patch_root_leaves_unknown_paths_global(folder: &str) {
    let repo = Repo::new("root-local-patch");
    let manifest = format!("{folder}Cargo.toml");
    let changed = format!("{folder}generate.txt");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (
            &manifest,
            "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[workspace]\nexclude = [\"tools\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched = { path = \".\" }\n",
        ),
        (&format!("{folder}Cargo.lock"), "version = 4\n"),
        (&format!("{folder}src/lib.rs"), ""),
        ("tools/Cargo.toml", "[package]\nname = \"t\"\nedition = \"2024\"\n"),
        ("tools/Cargo.lock", "version = 4\n"),
        ("tools/src/lib.rs", ""),
        (&changed, "data\n"),
    ]);
    let output = plan_command(&repo)
        .args(["plan", "--explain", "--changed", &changed])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    let expected = format!(
        "{manifest}: all:unknown-path:{changed}\ntools/Cargo.toml: all:unknown-path:{changed}\n"
    );
    assert!(selected(&output).starts_with(&expected), "{output:?}");
}
