// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;

use super::{
    NESTED_TARGET, TRIPLE, absolute, declaration, lock, prepared, record_test_run, refused,
    try_record_in, trybuild_tree,
};
use crate::io::Repo;

use super::super::{own_units, unit, velnor_ci, workspace_below_the_root};

fn dep_info(repo: &Repo, text: &str) -> String {
    let path = format!(
        "{NESTED_TARGET}/{TRIPLE}/debug/build/fixture/f00000000000000f/out/fixture-f00000000000000f.d"
    );
    unit(repo, &path, text);
    path
}

#[test]
fn a_relative_dep_info_path_that_no_nested_project_holds_is_refused() {
    let repo = prepared();
    unit(&repo, "rust/fixture/src/lib.rs", "");
    let file = dep_info(&repo, "x.d: src/lib.rs\n\nsrc/lib.rs:\n");
    record_test_run(&repo);

    refused(&repo, &file);
}

#[test]
fn a_relative_dep_info_path_through_a_symlink_out_of_the_root_is_refused() {
    let repo = prepared();
    symlink(
        absolute(&repo, "rust/lib"),
        repo.root()
            .join(NESTED_TARGET)
            .join("schemalane-macros/link"),
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    let file = dep_info(&repo, "x.d: link/src/lib.rs\n");
    record_test_run(&repo);

    refused(&repo, &file);
}

#[test]
fn a_relative_rerun_if_changed_of_a_path_package_is_refused() {
    let repo = prepared();
    let stdout = format!("{NESTED_TARGET}/debug/build/fixture/f00000000000000a/run/stdout");
    unit(&repo, &stdout, "cargo:rerun-if-changed=src/lib.rs\n");
    unit(
        &repo,
        &format!("{NESTED_TARGET}/schemalane-macros/Cargo.lock"),
        &lock(&[("proc-macro2", true), ("fixture", false)]),
    );
    record_test_run(&repo);

    refused(&repo, &stdout);
}

#[test]
fn the_target_directory_of_a_test_run_comes_from_cargo_build_target_dir() {
    let repo = workspace_below_the_root();
    own_units(&repo, "elsewhere/debug", &[]);
    declaration(&repo, "\"tests/trybuild\"");
    trybuild_tree(&repo, "elsewhere/tests/trybuild");
    let target = absolute(&repo, "elsewhere");
    let record = try_record_in(&repo, &target);
    assert!(record.status.success(), "{record:?}");

    let output = velnor_ci()
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root().join("runner-temp"))
        .env("CARGO_BUILD_TARGET_DIR", &target)
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(output.status.success(), "{output:?}");
}
