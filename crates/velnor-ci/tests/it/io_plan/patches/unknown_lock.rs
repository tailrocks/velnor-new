// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::plan_values;
use crate::io::Repo;

#[test]
fn missing_lockfile_selects_every_local_patch_consumer() {
    assert_unknown_lock_selects_consumers(None);
}

#[test]
fn unparsable_lockfile_selects_every_local_patch_consumer() {
    assert_unknown_lock_selects_consumers(Some("not = ["));
}

fn assert_unknown_lock_selects_consumers(lockfile: Option<&str>) {
    let repo = Repo::new("unknown-local-patch-consumers");
    let helper_lock =
        include_str!("../../../../../../generator/samples/helper-lock/view/.velnor/rust-ci.lock")
            .replace("0.1.81", "0.1.126");
    let mut files = vec![
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &helper_lock),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"app\", \"other\", \"patched\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched = { path = \"patched\" }\n",
        ),
        ("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        ("app/src/lib.rs", ""),
        ("other/Cargo.toml", "[package]\nname = \"other\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        ("other/src/lib.rs", ""),
        ("patched/Cargo.toml", "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        ("patched/src/lib.rs", ""),
    ];
    if let Some(lockfile) = lockfile {
        files.push(("Cargo.lock", lockfile));
    }
    repo.write_all(&files);

    let output = plan_values(
        &repo,
        super::super::plan_command(&repo),
        "patched/src/lib.rs",
    );
    assert!(
        output.contains("rust_root_package_args=-p app -p other -p patched\n"),
        "{output}"
    );
}
