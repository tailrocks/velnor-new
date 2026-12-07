// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{plan_command, selected, stale_plan_command};
use crate::io::Repo;

fn helper_pin(version: &str) -> String {
    include_str!("../../../../../generator/samples/helper-lock/view/.velnor/rust-ci.lock")
        .replace("0.1.81", version)
}

fn patch_repo(name: &str, lock: Option<&str>, pin: &str) -> Repo {
    let repo = Repo::new(name);
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", pin),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"app\", \"direct\", \"patched\", \"unrelated\", \"spare1\", \"spare2\", \"spare3\", \"other\"]\nexclude = [\"independent\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched = { path = \"patched\" }\n",
        ),
        (
            "app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\nwrapper = \"1.0\"\n",
        ),
        (
            "direct/Cargo.toml",
            "[package]\nname = \"direct\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\npatched = \"1.0\"\n",
        ),
        (
            "patched/Cargo.toml",
            "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "unrelated/Cargo.toml",
            "[package]\nname = \"unrelated\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "spare1/Cargo.toml",
            "[package]\nname = \"spare1\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "spare2/Cargo.toml",
            "[package]\nname = \"spare2\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "spare3/Cargo.toml",
            "[package]\nname = \"spare3\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "other/Cargo.toml",
            "[package]\nname = \"other\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "independent/Cargo.toml",
            "[package]\nname = \"independent\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("independent/Cargo.lock", "version = 4\n"),
    ]);
    for member in ["app", "direct", "patched", "unrelated", "spare1", "spare2", "spare3", "other", "independent"] {
        repo.write(&format!("{member}/src/lib.rs"), "");
    }
    if let Some(lock) = lock {
        repo.write("Cargo.lock", lock);
    }
    repo
}

fn transitive_lock() -> &'static str {
    r#"version = 4

[[package]]
name = "app"
version = "1.0.0"
dependencies = ["wrapper"]

[[package]]
name = "direct"
version = "1.0.0"
dependencies = ["patched 1.0.0"]

[[package]]
name = "patched"
version = "1.0.0"

[[package]]
name = "patched"
version = "2.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "unrelated"
version = "1.0.0"

[[package]]
name = "spare1"
version = "1.0.0"

[[package]]
name = "spare2"
version = "1.0.0"

[[package]]
name = "spare3"
version = "1.0.0"

[[package]]
name = "other"
version = "1.0.0"
dependencies = ["patched 2.0.0 (registry+https://github.com/rust-lang/crates.io-index)"]

[[package]]
name = "wrapper"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
dependencies = ["patched 1.0.0"]
"#
}

#[test]
fn patch_changes_select_direct_and_transitive_consumers_by_lock_identity() {
    let repo = patch_repo("patch-consumers", Some(transitive_lock()), &helper_pin("0.1.126"));
    let output = stale_plan_command(&repo)
        .args(["plan", "--explain", "--changed", "patched/src/lib.rs"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    let output = selected(&output);
    assert!(output.contains("  app possible-patch-dependency:patched\n"), "{output}");
    assert!(output.contains("  direct depends-on:patched\n"), "{output}");
    assert!(!output.contains("  other "), "{output}");
    assert!(!output.contains("  unrelated "), "{output}");
    assert!(output.contains("independent/Cargo.toml: none\n"), "{output}");
}

#[test]
fn missing_or_unparsable_lock_selects_all_members_of_only_the_patched_root() {
    for (name, lock) in [("patch-no-lock", None), ("patch-invalid-lock", Some("not a lock"))] {
        let repo = patch_repo(name, lock, &helper_pin("0.1.126"));
        let output = stale_plan_command(&repo)
            .args(["plan", "--explain", "--changed", "patched/src/lib.rs"])
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert!(output.status.success(), "{output:?}");
        let output = selected(&output);
        assert!(output.contains("Cargo.toml: all:most-packages:"), "{output}");
        assert!(output.contains("  unrelated "), "{output}");
        assert!(output.contains("independent/Cargo.toml: none\n"), "{output}");
    }
}

#[test]
fn pre_gate_helper_selects_only_the_patched_package_and_direct_workspace_consumer() {
    let repo = patch_repo("patch-old-helper", Some(transitive_lock()), &helper_pin("0.1.125"));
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
    assert!(output.contains("independent/Cargo.toml: none\n"), "{output}");
}

#[test]
fn changing_an_unread_file_outside_the_patch_directory_keeps_unknown_path_behavior() {
    let repo = patch_repo("patch-unread-control", Some(transitive_lock()), &helper_pin("0.1.126"));
    repo.write("scripts/unread.sh", "printf unused\n");
    let output = plan_command(&repo)
        .args(["plan", "--explain", "--changed", "scripts/unread.sh"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        selected(&output),
        "Cargo.toml: all:unknown-path:scripts/unread.sh\nindependent/Cargo.toml: all:unknown-path:scripts/unread.sh\n"
    );
}
