// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Output;

use super::migration::outputs::run_outputs;
use super::{audit, velnor_ci};
use crate::io::Repo;
use velnor_ci::inputs::restored_units_file;
use velnor_test_support::{ci_safe_cargo_env, real_cargo_str};

const LIBRARY: &str = "rust/lib/Cargo.toml";

fn manifest(version: &str) -> String {
    format!(
        "[package]\nname = \"lib\"\nversion = \"{version}\"\nedition = \"2024\"\nbuild = \"build.rs\"\n"
    )
}

fn library_that_reruns_on_its_manifest() -> Repo {
    let repo = Repo::new("restored-run");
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
    repo.commit();
    repo
}

fn build(repo: &Repo) {
    let mut command = velnor_ci();
    let output = ci_safe_cargo_env(&mut command)
        .current_dir(repo.root().join("rust"))
        .args(["inputs", "build", "--", &real_cargo_str()])
        .args(["build", "--workspace", "--all-targets"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
}

fn save_then_restore(repo: &Repo) {
    for args in [["inputs", "save"], ["inputs", "restore"]] {
        let output = velnor_ci()
            .current_dir(repo.root().join("rust"))
            .args(args)
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert!(output.status.success(), "{args:?}: {output:?}");
    }
}

fn forget_the_restored_digest_of_the_run(repo: &Repo) {
    let runs = run_outputs(&repo.root().join("rust/target/debug/build"), "lib");
    assert_eq!(runs.len(), 1);
    let hash = runs
        .into_iter()
        .next()
        .unwrap_or_else(|| unreachable!())
        .unit;
    let path = repo
        .root()
        .join("rust/target")
        .join(restored_units_file("rust/"));
    let text = fs::read_to_string(&path).unwrap_or_else(|e| unreachable!("{e}"));
    let prefix = format!("restored {hash} ");
    assert!(text.lines().any(|line| line.starts_with(&prefix)), "{text}");
    let changed: Vec<String> = text
        .lines()
        .map(|line| {
            if line.starts_with(&prefix) {
                format!("{prefix}{}", "0".repeat(64))
            } else {
                line.to_owned()
            }
        })
        .collect();
    fs::write(&path, changed.join("\n") + "\n").unwrap_or_else(|e| unreachable!("{e}"));
}

fn rebuilt_under_a_new_version(repo: &Repo) {
    repo.write_unstaged(LIBRARY, &manifest("0.2.0"));
    build(repo);
}

fn refused(output: &Output) {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("output stale: input Cargo.toml"),
        "{output:?}"
    );
}

#[test]
fn a_restored_build_script_run_that_no_unit_of_this_build_owns_does_not_refuse_the_audit() {
    let repo = library_that_reruns_on_its_manifest();
    build(&repo);
    save_then_restore(&repo);
    rebuilt_under_a_new_version(&repo);

    let output = audit(&repo, &["--write"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(repo.root().join(".velnor/rust-inputs.lock").exists());
}

#[test]
fn a_restored_build_script_run_whose_output_no_longer_matches_the_restore_still_refuses_the_audit()
{
    let repo = library_that_reruns_on_its_manifest();
    build(&repo);
    save_then_restore(&repo);
    forget_the_restored_digest_of_the_run(&repo);
    rebuilt_under_a_new_version(&repo);

    refused(&audit(&repo, &["--write"]));
    assert!(!repo.root().join(".velnor/rust-inputs.lock").exists());
}

#[test]
fn a_build_script_run_of_this_build_whose_input_changed_still_refuses_the_audit() {
    let repo = library_that_reruns_on_its_manifest();
    build(&repo);
    repo.write_unstaged(LIBRARY, &format!("{}\n", manifest("0.1.0")));

    refused(&audit(&repo, &["--write"]));
    assert!(!repo.root().join(".velnor/rust-inputs.lock").exists());
}
