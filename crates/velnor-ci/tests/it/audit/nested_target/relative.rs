// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;

use super::{
    NESTED_TARGET, REGISTRY, TRIPLE, absolute, declaration, lock, prepared, record_test_run,
    refused, try_record_in, try_run, trybuild_tree,
};
use crate::io::Repo;

use super::super::{own_units, unit, velnor_ci, workspace_below_the_root};

fn fixture_project(repo: &Repo, name: &str) {
    unit(
        repo,
        &format!("{NESTED_TARGET}/proj/Cargo.toml"),
        &format!("[package]\nname = \"{name}\"\n"),
    );
}

const ESCAPE: &str = "cargo:rerun-if-changed=../../../../../../../../rust/fixture/data.sql\n";

fn stdout_of(repo: &Repo, package: &str) -> String {
    let stdout = format!("{NESTED_TARGET}/debug/build/{package}/f00000000000000a/run/stdout");
    unit(repo, &stdout, ESCAPE);
    stdout
}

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
    fixture_project(&repo, "fixture");
    symlink(
        absolute(&repo, "rust/lib"),
        repo.root().join(NESTED_TARGET).join("proj/link"),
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
        &lock(&[("proc-macro2", REGISTRY), ("fixture", "")]),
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

#[test]
fn a_bare_main_rs_of_a_unit_in_another_package_is_refused() {
    let repo = prepared();
    unit(&repo, "rust/fixture/main.rs", "fn main() {}\n");
    let file = dep_info(&repo, "x.d: main.rs\n\nmain.rs:\n");
    record_test_run(&repo);

    refused(&repo, &file);
}

#[test]
fn a_decoy_file_in_a_project_of_another_package_is_refused() {
    let repo = prepared();
    unit(
        &repo,
        &format!("{NESTED_TARGET}/schemalane-macros/src/lib.rs"),
        "",
    );
    let file = dep_info(&repo, "x.d: src/lib.rs\n");
    record_test_run(&repo);

    refused(&repo, &file);
}

#[test]
fn two_projects_with_the_package_of_a_unit_leave_its_relative_paths_unproven() {
    let repo = prepared();
    unit(
        &repo,
        &format!("{NESTED_TARGET}/twin/Cargo.toml"),
        "[package]\nname = \"schemalane-macros-tests\"\n",
    );
    record_test_run(&repo);

    refused(
        &repo,
        &format!(
            "{NESTED_TARGET}/{TRIPLE}/debug/build/schemalane-macros-tests/f00000000000000e/out/schemalane_macros_tests-f00000000000000e.d"
        ),
    );
}

#[test]
fn a_climbing_rerun_if_changed_is_refused_whatever_the_lock_says() {
    for case in ["edited lock", "second project", "registry name", "git file"] {
        let repo = prepared();
        let lock_path = format!("{NESTED_TARGET}/schemalane-macros/Cargo.lock");
        let package = if case == "registry name" {
            "proc-macro2"
        } else {
            "fixture"
        };
        match case {
            "edited lock" => unit(
                &repo,
                &lock_path,
                &lock(&[("proc-macro2", REGISTRY), ("fixture", REGISTRY)]),
            ),
            "second project" => {
                unit(
                    &repo,
                    &format!("{NESTED_TARGET}/other/Cargo.toml"),
                    "[package]\nname = \"other\"\n",
                );
                unit(
                    &repo,
                    &format!("{NESTED_TARGET}/other/Cargo.lock"),
                    &lock(&[("fixture", REGISTRY)]),
                );
            }
            "git file" => unit(
                &repo,
                &lock_path,
                &lock(&[
                    ("proc-macro2", REGISTRY),
                    ("fixture", "git+file:///repo#abc"),
                ]),
            ),
            _ => {}
        }
        let stdout = stdout_of(&repo, package);
        record_test_run(&repo);

        refused(&repo, &stdout);
    }
}

#[test]
fn a_git_file_package_is_not_external_even_without_climbing() {
    let repo = prepared();
    unit(
        &repo,
        &format!("{NESTED_TARGET}/schemalane-macros/Cargo.lock"),
        &lock(&[
            ("proc-macro2", REGISTRY),
            ("fixture", "git+file:///repo#abc"),
        ]),
    );
    let stdout = format!("{NESTED_TARGET}/debug/build/fixture/f00000000000000a/run/stdout");
    unit(&repo, &stdout, "cargo:rerun-if-changed=data.sql\n");
    record_test_run(&repo);

    refused(&repo, &stdout);
}

#[test]
fn an_explicit_target_dir_of_a_test_record_is_kept() {
    let repo = workspace_below_the_root();
    let other = absolute(&repo, "rust/other");
    let run = try_run(&repo, &["test", "--target-dir", &other]);
    assert!(run.status.success(), "{run:?}");
    let records = std::fs::read_to_string(repo.root().join("runner-temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(
        records.contains(&format!("\"target_directory\":\"{other}\"")),
        "{records}"
    );
}

#[test]
fn a_relative_path_that_leaves_the_owning_project_for_the_root_is_refused() {
    let repo = prepared();
    fixture_project(&repo, "fixture");
    let file = dep_info(&repo, "x.d: ../schemalane-macros/main.rs\n");
    record_test_run(&repo);

    refused(&repo, &file);
}

#[test]
fn a_package_that_two_project_locks_list_is_not_external() {
    let repo = prepared();
    unit(
        &repo,
        &format!("{NESTED_TARGET}/schemalane-macros/Cargo.lock"),
        &lock(&[("proc-macro2", REGISTRY), ("fixture", REGISTRY)]),
    );
    unit(
        &repo,
        &format!("{NESTED_TARGET}/other/Cargo.toml"),
        "[package]\nname = \"other\"\n",
    );
    unit(
        &repo,
        &format!("{NESTED_TARGET}/other/Cargo.lock"),
        &lock(&[("fixture", REGISTRY)]),
    );
    let stdout = format!("{NESTED_TARGET}/debug/build/fixture/f00000000000000a/run/stdout");
    unit(&repo, &stdout, "cargo:rerun-if-changed=data.sql\n");
    record_test_run(&repo);

    refused(&repo, &stdout);
}
