// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use super::nested_target::{absolute, audit_recorded, record_test_run};
use super::{placed, unit};
use crate::io::Repo;

const TARGET: &str = "rust/target/debug";
const NESTED: &str = "rust/target/tests/trybuild";

#[test]
fn nested_dep_info_attributes_tracked_reads_to_every_workspace_member() {
    let repo = workspace();
    library_units(&repo);
    unit(&repo, &format!("{NESTED}/CACHEDIR.TAG"), "");
    unit(&repo, &format!("{NESTED}/.rustc_info.json"), "{}");
    let source = absolute(&repo, "rust/lib/src/lib.rs");
    unit(
        &repo,
        &format!("{NESTED}/debug/deps/trybuild-f00000000000000d.d"),
        &format!("out.d: {source}\n"),
    );
    record_test_run(&repo);

    let output = audit_recorded(&repo);
    assert!(output.status.success(), "{output:?}");
    let lock = fs::read_to_string(repo.root().join(".velnor/rust-inputs.lock"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(lock.contains("rust/lib/src/lib.rs\tapp"), "{lock}");
}

#[test]
fn an_unreadable_or_symlinked_nested_dep_info_fails_closed() {
    let dep_info = format!("{NESTED}/debug/deps/trybuild-f00000000000000d.d");
    for symlinked in [false, true] {
        let repo = nested_repo();
        if symlinked {
            unit(&repo, "rust/elsewhere.d", "out.d: lib/src/lib.rs\n");
            fs::create_dir_all(repo.root().join(format!("{NESTED}/debug/deps")))
                .unwrap_or_else(|error| unreachable!("{error}"));
            std::os::unix::fs::symlink(
                repo.root().join("rust/elsewhere.d"),
                repo.root().join(&dep_info),
            )
            .unwrap_or_else(|error| unreachable!("{error}"));
        } else {
            unit(&repo, &dep_info, "");
            fs::write(repo.root().join(&dep_info), [0xff])
                .unwrap_or_else(|error| unreachable!("{error}"));
        }

        record_test_run(&repo);
        let output = audit_recorded(&repo);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("trybuild-f00000000000000d.d"),
            "{output:?}"
        );
        assert!(!repo.root().join(".velnor/rust-inputs.lock").exists());
    }
}

#[test]
fn an_empty_nested_dot_d_file_is_refused() {
    let repo = nested_repo();
    let file = format!("{NESTED}/debug/deps/unrelated.d");
    unit(&repo, &file, "");

    record_test_run(&repo);
    let output = audit_recorded(&repo);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unrelated.d"),
        "{output:?}"
    );
    assert!(!repo.root().join(".velnor/rust-inputs.lock").exists());
}

fn nested_repo() -> Repo {
    let repo = workspace();
    library_units(&repo);
    unit(&repo, &format!("{NESTED}/CACHEDIR.TAG"), "");
    unit(&repo, &format!("{NESTED}/.rustc_info.json"), "{}");
    repo
}

fn workspace() -> Repo {
    let repo = Repo::new("nested-target-attribution");
    unit(&repo, ".gitignore", "target/\n");
    unit(&repo, "mise.toml", &crate::toolchain::mise_rust_pin());
    unit(
        &repo,
        "rust/Cargo.toml",
        "[workspace]\nmembers = [\"app\", \"lib\"]\nresolver = \"3\"\n",
    );
    unit(
        &repo,
        "rust/Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.0.0\"\n\n[[package]]\nname = \"lib\"\nversion = \"0.0.0\"\n",
    );
    for package in ["app", "lib"] {
        unit(
            &repo,
            &format!("rust/{package}/Cargo.toml"),
            &format!("[package]\nname = \"{package}\"\nedition = \"2024\"\n"),
        );
        unit(&repo, &format!("rust/{package}/src/lib.rs"), "");
    }
    unit(
        &repo,
        ".velnor/rust-ci.toml",
        "nested_target_dirs = [\"tests/trybuild\"]\n",
    );
    repo.git(&["add", "--all"]);
    repo
}

fn library_units(repo: &Repo) {
    placed(repo, TARGET);
    for (package, base) in [("app", 1_u64), ("lib", 3_u64)] {
        for (offset, kind) in [(0_u64, "lib"), (1, "test-lib")] {
            let hash = format!("{:016x}", base + offset);
            unit(
                repo,
                &format!("{TARGET}/deps/{package}-{hash}.d"),
                &format!("out.d: {package}/src/lib.rs\n"),
            );
            unit(
                repo,
                &format!("{TARGET}/.fingerprint/{package}-{hash}/{kind}-{package}"),
                "",
            );
        }
    }
}
