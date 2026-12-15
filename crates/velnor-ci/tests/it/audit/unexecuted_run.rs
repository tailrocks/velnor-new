// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use std::process::Output;

use super::velnor_ci;
use crate::io::Repo;
use velnor_test_support::{ci_safe_cargo_env, real_cargo_str};

const LIBRARY: &str = "rust/lib/Cargo.toml";

fn manifest(version: &str) -> String {
    format!(
        "[package]\nname = \"lib\"\nversion = \"{version}\"\nedition = \"2024\"\nbuild = \"build.rs\"\n"
    )
}

fn library_that_reruns_on_its_manifest() -> Repo {
    let repo = Repo::new("unexecuted-run");
    let mise = crate::toolchain::mise_rust_pin();
    repo.write_all(&[
        ("mise.toml", mise.as_str()),
        (
            "rust/Cargo.toml",
            "[workspace]\nmembers = [\"lib\"]\nresolver = \"3\"\n",
        ),
        ("rust/Cargo.lock", "version = 4\n"),
        (LIBRARY, manifest("0.1.0").as_str()),
        ("rust/lib/src/lib.rs", "pub fn value() -> u32 { 1 }\n"),
        (
            "rust/lib/build.rs",
            "fn main() { println!(\"cargo:rerun-if-changed=Cargo.toml\"); }\n",
        ),
    ]);
    repo
}

fn build(repo: &Repo, temp: &Path) -> Output {
    let mut command = velnor_ci();
    ci_safe_cargo_env(&mut command)
        .env("RUNNER_TEMP", temp)
        .current_dir(repo.root().join("rust"))
        .args(["run", "--", env!("CARGO_BIN_EXE_velnor-ci")])
        .args(["inputs", "build", "--", &real_cargo_str()])
        .args([
            "build",
            "--workspace",
            "--all-targets",
            "--message-format=json-render-diagnostics",
        ])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"))
}

fn audit_in(repo: &Repo, temp: &Path) -> Output {
    velnor_ci()
        .env("RUNNER_TEMP", temp)
        .current_dir(repo.root())
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"))
}

fn temp(repo: &Repo, name: &str) -> std::path::PathBuf {
    let path = repo.root().join(name);
    fs::create_dir_all(&path).unwrap_or_else(|e| unreachable!("{e}"));
    path
}

fn restore_then_rebuild_under_a_new_version(repo: &Repo, restored: &Path, current: &Path) {
    let first = build(repo, restored);
    assert!(first.status.success(), "{first:?}");
    repo.write_unstaged(LIBRARY, &manifest("0.2.0"));
    let second = build(repo, current);
    assert!(second.status.success(), "{second:?}");
}

#[test]
fn a_build_script_run_that_this_job_never_executed_does_not_refuse_the_audit() {
    let repo = library_that_reruns_on_its_manifest();
    let restored = temp(&repo, "restored-temp");
    let current = temp(&repo, "current-temp");
    restore_then_rebuild_under_a_new_version(&repo, &restored, &current);

    let output = audit_in(&repo, &current);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(repo.root().join(".velnor/rust-inputs.lock").exists());
}

#[test]
fn a_stale_build_script_run_that_this_job_executed_still_refuses_the_audit() {
    let repo = library_that_reruns_on_its_manifest();
    let shared = temp(&repo, "shared-temp");
    restore_then_rebuild_under_a_new_version(&repo, &shared, &shared);

    let output = audit_in(&repo, &shared);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("output stale: input Cargo.toml"),
        "{output:?}"
    );
    assert!(!repo.root().join(".velnor/rust-inputs.lock").exists());
}
