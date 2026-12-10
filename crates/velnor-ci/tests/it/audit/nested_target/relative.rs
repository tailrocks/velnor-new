// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::{
    DEBUG, SCRIPTS, TRIPLE, absolute, audit_recorded, declaration, prepared, quiet_workspace,
    record_test_run, try_record, try_record_in, trybuild_tree,
};

use super::super::{command, own_units, unit, velnor_ci};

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
fn a_test_run_asks_cargo_nothing_before_it_starts_the_tests() {
    let repo = prepared();
    repo.write_unstaged(
        "fake/cargo",
        "#!/bin/sh\nprintf '%s\\n' \"$1\" >> \"$CALLS\"\n",
    );
    let fake = repo.root().join("fake");
    fs::set_permissions(fake.join("cargo"), fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|error| unreachable!("{error}"));
    fs::create_dir_all(repo.root().join("runner-temp"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths([fake].into_iter().chain(std::env::split_paths(&path)))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let calls = repo.root().join("calls");

    let output = command(env!("CARGO_BIN_EXE_velnor-ci"))
        .current_dir(repo.root().join("rust"))
        .env("RUNNER_TEMP", repo.root().join("runner-temp"))
        .env("PATH", path)
        .env("CALLS", &calls)
        .args(["run", "--", "cargo", "test"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));

    assert!(output.status.success(), "{output:?}");
    let calls = fs::read_to_string(calls).unwrap_or_else(|error| unreachable!("{error}"));
    assert!(calls.lines().any(|call| call == "test"), "{calls}");
    assert!(!calls.lines().any(|call| call == "metadata"), "{calls}");
}

#[test]
fn a_declared_root_is_not_walked_so_a_deep_tree_in_it_does_not_fail_the_audit() {
    let repo = prepared();
    let deep = "d/".repeat(70);
    unit(&repo, &format!("rust/target/tests/trybuild/{deep}file"), "");
    record_test_run(&repo);

    let output = audit_recorded(&repo);
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_declared_directory_in_an_active_custom_profile_is_refused() {
    let triple = format!("{TRIPLE}/ci");
    for (profile, declared) in [("ci", "ci/build"), (triple.as_str(), triple.as_str())] {
        let repo = quiet_workspace();
        own_units(&repo, DEBUG, SCRIPTS);
        declaration(&repo, &format!("\"{declared}\""));
        unit(&repo, &format!("rust/target/{profile}/.cargo-lock"), "");
        unit(
            &repo,
            &format!("rust/target/{profile}/build/lib/f00000000000000d/out/lib.d"),
            "",
        );

        let built = try_record(&repo, "cargo-nextest", &["nextest", "run"], None);

        assert_eq!(built.status.code(), Some(1), "{declared}: {built:?}");
        assert!(
            String::from_utf8_lossy(&built.stderr).contains("Cargo profile directory"),
            "{declared}: {built:?}"
        );
    }
}
