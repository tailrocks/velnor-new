// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Output;

use super::{audit, command, own_units, unit, velnor_ci, workspace_below_the_root};
use crate::io::Repo;
use velnor_test_support::real_cargo_str;

mod refusals;

pub(super) const DEBUG: &str = "rust/target/debug";
pub(super) const NESTED_TARGET: &str = "rust/target/tests/trybuild";
const UNMATCHED: &str = "unit with no fingerprint";
const TRIPLE: &str = "x86_64-unknown-linux-gnu";

pub(super) fn declaration(repo: &Repo, value: &str) {
    repo.write(
        ".velnor/rust-ci.toml",
        &format!("nested_target_dirs = [{value}]\n"),
    );
}

pub(super) fn markers(repo: &Repo, directory: &str) {
    unit(repo, &format!("{directory}/CACHEDIR.TAG"), "");
    unit(repo, &format!("{directory}/.rustc_info.json"), "{}");
}

/// A `cargo` or `cargo-nextest` that passes `metadata` to the real cargo and otherwise does
/// nothing, so `velnor-ci inputs build` records the invocation it was given.
fn drivers(repo: &Repo) {
    for name in ["cargo", "cargo-nextest"] {
        repo.write_unstaged(
            &format!("driver/{name}"),
            &format!(
                "#!/bin/sh\n[ \"$1\" = metadata ] && exec \"{}\" \"$@\"\nexit 0\n",
                real_cargo_str()
            ),
        );
        let path = repo.root().join("driver").join(name);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|error| unreachable!("{error}"));
    }
}

/// Records one invocation the way the generated jobs do, through the public
/// `velnor-ci run -- velnor-ci inputs build -- <driver> <args>`.
/// `target_dir` becomes `CARGO_TARGET_DIR` of that run.
pub(super) fn try_record(
    repo: &Repo,
    program: &str,
    args: &[&str],
    target_dir: Option<&str>,
) -> Output {
    drivers(repo);
    fs::create_dir_all(repo.root().join("runner-temp"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let mut build = command(env!("CARGO_BIN_EXE_velnor-ci"));
    if let Some(dir) = target_dir {
        build.env("CARGO_TARGET_DIR", dir);
    }
    build
        .current_dir(repo.root().join("rust"))
        .env("RUNNER_TEMP", repo.root().join("runner-temp"))
        .args([
            "run",
            "--",
            env!("CARGO_BIN_EXE_velnor-ci"),
            "inputs",
            "build",
            "--",
        ])
        .arg(repo.root().join("driver").join(program))
        .args(args)
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"))
}

pub(super) fn record(repo: &Repo, program: &str, args: &[&str], target_dir: Option<&str>) {
    let built = try_record(repo, program, args, target_dir);
    assert!(built.status.success(), "{built:?}");
}

pub(super) fn record_test_run(repo: &Repo) {
    record(repo, "cargo-nextest", &["nextest", "run"], None);
}

pub(super) fn audit_recorded(repo: &Repo) -> Output {
    velnor_ci()
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root().join("runner-temp"))
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"))
}

pub(super) fn refused(repo: &Repo, named: &str) {
    let output = audit_recorded(repo);
    assert_eq!(output.status.code(), Some(1), "{named}: {output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(named),
        "{named}: {output:?}"
    );
    assert!(
        !repo.root().join(".velnor/rust-inputs.lock").exists(),
        "{named}: a lock was written"
    );
}

pub(super) fn absolute(repo: &Repo, path: &str) -> String {
    let root = fs::canonicalize(repo.root()).unwrap_or_else(|error| unreachable!("{error}"));
    root.join(path).display().to_string()
}

/// The tree that schemalane's trybuild test leaves in `target/tests/trybuild`, captured from a
/// real `cargo test -p schemalane-macros --test trybuild` run (Cargo 1.100.1,
/// `CARGO_TARGET_DIR=<checkout>/target`, as in the #104 job):
///
/// ```text
/// .rustc_info.json  CACHEDIR.TAG (in <triple>/)  schemalane-macros/{Cargo.toml,Cargo.lock,main.rs}
/// debug/build/proc-macro2/<h>/{fingerprint,out,run/{invoked.timestamp,root-output,stderr,stdout}}
/// <triple>/debug/build/schemalane-macros-tests/<h>/{fingerprint,out/trybuild000-<h>.d}
/// <triple>/debug/build/schemalane-macros-tests/<h>/out/schemalane_macros_tests-<h>.d  (`main.rs`)
/// ```
///
/// The failing `trybuild000-<h>.d` has absolute prerequisites. Two other files are the negative
/// controls the audit must accept: the registry build script's `run/stdout` (relative
/// `rerun-if-changed`) and the generated project's `main.rs`, relative to an untracked project.
pub(super) fn trybuild_tree(repo: &Repo, root: &str) {
    markers(repo, root);
    let out = format!("{root}/{TRIPLE}/debug/build/schemalane-macros-tests");
    let source = absolute(repo, "rust/lib/src/lib.rs");
    unit(
        repo,
        &format!("{out}/f00000000000000d/out/trybuild000-f00000000000000d.d"),
        &format!("{root}/x.d: {source}\n\n{root}/x.rmeta: {source}\n"),
    );
    unit(
        repo,
        &format!("{root}/schemalane-macros/Cargo.toml"),
        "[package]\n",
    );
    unit(
        repo,
        &format!("{root}/schemalane-macros/main.rs"),
        "fn main() {}\n",
    );
    unit(
        repo,
        &format!("{out}/f00000000000000e/out/schemalane_macros_tests-f00000000000000e.d"),
        &format!("{root}/y.d: main.rs\n\n{root}/y.rmeta: main.rs\n"),
    );
    unit(
        repo,
        &format!("{root}/debug/build/proc-macro2/f00000000000000b/run/stdout"),
        "cargo:rerun-if-changed=build.rs\ncargo:rerun-if-changed=src/probe.rs\ncargo:rerun-if-env-changed=RUSTC_BOOTSTRAP\n",
    );
}

fn prepared() -> Repo {
    let repo = workspace_below_the_root();
    own_units(&repo, DEBUG, &[]);
    declaration(&repo, "\"tests/trybuild\"");
    trybuild_tree(&repo, NESTED_TARGET);
    repo
}

#[test]
fn a_declared_recorded_trybuild_root_in_the_schemalane_layout_is_exempt() {
    for target in [Some("rust/target"), None] {
        let repo = prepared();
        let target = target.map(|path| absolute(&repo, path));
        record(
            &repo,
            "cargo-nextest",
            &["nextest", "run"],
            target.as_deref(),
        );

        let output = audit_recorded(&repo);
        assert!(output.status.success(), "{target:?}: {output:?}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("foreign nested Cargo target roots"),
            "{stdout}"
        );
        assert!(stdout.contains(NESTED_TARGET), "{stdout}");
        let lock = fs::read_to_string(repo.root().join(".velnor/rust-inputs.lock"))
            .unwrap_or_else(|error| unreachable!("{error}"));
        assert!(lock.contains("rust/lib/src/lib.rs\tapp"), "{lock}");
    }
}

#[test]
fn a_cargo_test_record_exempts_the_declared_root_too() {
    let repo = prepared();
    record(&repo, "cargo", &["test"], None);
    let output = audit_recorded(&repo);
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_declared_root_is_not_exempt_by_a_marker_or_by_a_record_that_is_not_a_test_run_of_the_audited_target()
 {
    for case in ["build only", "no record", "other target directory"] {
        let repo = workspace_below_the_root();
        own_units(&repo, DEBUG, &[]);
        declaration(&repo, "\"tests/trybuild\"");
        markers(&repo, NESTED_TARGET);
        unit(
            &repo,
            &format!(
                "{NESTED_TARGET}/{TRIPLE}/debug/build/schemalane-macros-tests/f00000000000000d/out/trybuild000-f00000000000000d.d"
            ),
            &format!("x.d: {}\n", absolute(&repo, "rust/lib/src/lib.rs")),
        );
        match case {
            "build only" => record(&repo, "cargo", &["build"], None),
            "no record" => fs::create_dir_all(repo.root().join("runner-temp"))
                .unwrap_or_else(|error| unreachable!("{error}")),
            _ => {
                let elsewhere = absolute(&repo, "elsewhere");
                record(
                    &repo,
                    "cargo-nextest",
                    &["nextest", "run"],
                    Some(&elsewhere),
                );
            }
        }
        refused(&repo, NESTED_TARGET);
    }
}

#[test]
fn an_undeclared_marker_bearing_trybuild_target_is_audited() {
    let repo = workspace_below_the_root();
    own_units(&repo, DEBUG, &[]);
    trybuild_tree(&repo, NESTED_TARGET);
    record_test_run(&repo);

    refused(&repo, UNMATCHED);
}

#[test]
fn an_existing_non_directory_nested_target_is_rejected() {
    for symlinked in [false, true] {
        let repo = workspace_below_the_root();
        own_units(&repo, DEBUG, &[]);
        declaration(&repo, "\"tests/trybuild\"");
        let target = repo.root().join("rust/target");
        let path = target.join("tests/trybuild");
        fs::create_dir_all(path.parent().unwrap_or_else(|| unreachable!()))
            .unwrap_or_else(|error| unreachable!("{error}"));
        if symlinked {
            fs::create_dir_all(target.join("real")).unwrap_or_else(|error| unreachable!("{error}"));
            std::os::unix::fs::symlink(target.join("real"), &path)
                .unwrap_or_else(|error| unreachable!("{error}"));
        } else {
            fs::write(&path, "not a directory").unwrap_or_else(|error| unreachable!("{error}"));
        }
        let built = try_record(&repo, "cargo-nextest", &["nextest", "run"], None);
        assert!(!built.status.success(), "symlink={symlinked}: {built:?}");
        assert!(
            String::from_utf8_lossy(&built.stderr)
                .contains("must be an existing directory and not a symlink"),
            "symlink={symlinked}: {built:?}"
        );
    }
}

#[test]
fn a_nested_target_path_with_build_component_uses_its_own_profile() {
    let repo = workspace_below_the_root();
    own_units(&repo, DEBUG, &[]);
    let nested = "rust/target/tests/build/trybuild";
    declaration(&repo, "\"tests/build/trybuild\"");
    markers(&repo, nested);
    unit(
        &repo,
        &format!("{nested}/debug/deps/trybuild000-f00000000000000d.d"),
        &format!("out.d: {}\n", absolute(&repo, "rust/lib/src/lib.rs")),
    );
    record_test_run(&repo);

    let output = audit_recorded(&repo);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(nested), "{stdout}");
}

#[test]
fn marker_files_in_profiles_deps_and_custom_build_directories_exempt_nothing() {
    let cases = [
        (
            "rust/target/debug",
            "rust/target/debug/deps/foreign000-f00000000000000d.d",
        ),
        (
            "rust/target/debug/deps",
            "rust/target/debug/deps/foreign000-f00000000000000d.d",
        ),
        (
            "rust/target/custom/build/lib-f00000000000000e/f00000000000000e",
            "rust/target/custom/build/lib-f00000000000000e/f00000000000000e/deps/foreign000-f00000000000000d.d",
        ),
    ];
    for (directory, dep_info) in cases {
        let repo = workspace_below_the_root();
        markers(&repo, directory);
        unit(&repo, dep_info, "out.d: /foreign/trybuild/src.rs\n");

        let output = audit(&repo, &["--write"]);
        assert_eq!(output.status.code(), Some(1), "{directory}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(UNMATCHED),
            "{directory}: {output:?}"
        );
    }
}

#[test]
fn a_nested_target_declaration_does_not_excuse_missing_owned_root_units() {
    let repo = workspace_below_the_root();
    own_units(&repo, DEBUG, &["lib"]);
    declaration(&repo, "\"tests/trybuild\"");
    trybuild_tree(&repo, NESTED_TARGET);
    record_test_run(&repo);

    refused(&repo, "for lib (rust/lib/Cargo.toml) target lib");
}

#[test]
fn invalid_nested_target_declarations_are_rejected() {
    for (config, error) in [
        ("nested_target_dirs = [\"..\"]\n", "must not contain `..`"),
        (
            "nested_target_dirs = [\"/tmp/target/tests/trybuild\"]\n",
            "must be relative",
        ),
        (
            "nested_target_dirs = [\"tests//trybuild\"]\n",
            "must be normalized",
        ),
        (
            "nested_target_dirs = [\".\"]\n",
            "must be below the target root",
        ),
        (
            "nested_target_dirs = [\"debug\"]\n",
            "needs two or more path components",
        ),
        (
            "nested_target_dirs = [\"tgt\"]\n",
            "needs two or more path components",
        ),
        (
            "nested_target_dirs = [\"debug/build\"]\n",
            "Cargo profile directory",
        ),
        (
            "nested_target_dirs = [\"tests/trybuild\", \"tests/trybuild\"]\n",
            "is duplicated",
        ),
    ] {
        let repo = workspace_below_the_root();
        repo.write(".velnor/rust-ci.toml", config);
        let output = audit(&repo, &["--write"]);
        assert_eq!(output.status.code(), Some(1), "{config}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(error),
            "{config}: {output:?}"
        );
    }
}
