// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{
    SCRIPTS, absolute, declaration, quiet_workspace, try_record_in, try_run, trybuild_tree,
};

use super::super::{own_units, velnor_ci};

#[test]
fn the_target_directory_of_a_test_run_comes_from_cargo_build_target_dir() {
    let repo = quiet_workspace();
    own_units(&repo, "elsewhere/debug", SCRIPTS);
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
fn an_explicit_target_dir_of_a_test_record_is_kept() {
    let repo = quiet_workspace();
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
