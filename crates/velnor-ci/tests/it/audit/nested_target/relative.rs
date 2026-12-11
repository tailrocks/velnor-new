// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::trusted::lock_text;
use super::{
    DEBUG, SCRIPTS, TRIPLE, UNMATCHED, absolute, audit_recorded, declaration, prepared,
    quiet_workspace, record_from, refused, try_record, try_record_in, trybuild_tree,
};
use crate::io::Repo;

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

fn member_outside_the_root_directory() -> Repo {
    let repo = Repo::new("audit-nested-outside-member");
    unit(&repo, ".gitignore", "target/\n");
    unit(&repo, "mise.toml", &crate::toolchain::mise_rust_pin());
    unit(
        &repo,
        "root/Cargo.toml",
        "[workspace]\nmembers = [\"../member\"]\nresolver = \"3\"\n",
    );
    unit(
        &repo,
        "root/Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"member\"\nversion = \"0.1.0\"\n",
    );
    unit(
        &repo,
        "member/Cargo.toml",
        "[package]\nname = \"member\"\nversion = \"0.1.0\"\nedition = \"2024\"\nworkspace = \"../root\"\n",
    );
    unit(&repo, "member/src/lib.rs", "");
    declaration(&repo, "\"tests/trybuild\"");
    repo.git(&["add", "--all"]);
    for (hash, kind) in [
        ("f000000000000001", "lib-member"),
        ("f000000000000009", "test-lib-member"),
    ] {
        unit(
            &repo,
            &format!("root/target/debug/deps/member-{hash}.d"),
            "out.d: ../member/src/lib.rs\n",
        );
        unit(
            &repo,
            &format!("root/target/debug/.fingerprint/member-{hash}/{kind}"),
            "",
        );
    }
    unit(
        &repo,
        "root/target/tests/trybuild/debug/deps/trybuild000-f00000000000000d.d",
        &format!("out.d: {}\n", absolute(&repo, "member/src/lib.rs")),
    );
    repo
}

#[test]
fn a_test_run_from_a_member_outside_the_root_directory_is_recorded() {
    let repo = member_outside_the_root_directory();
    record_from(&repo, "member", &["test"]);
    let output = audit_recorded(&repo);
    assert!(output.status.success(), "{output:?}");
    let lock = lock_text(&repo);
    assert!(lock.contains(".\tmember"), "{lock}");

    let repo = member_outside_the_root_directory();
    record_from(&repo, "member", &["build"]);
    refused(&repo, UNMATCHED);
}

#[test]
fn nextest_aliases_and_bench_take_the_options_of_a_nextest_run() {
    for subcommand in ["r", "bench", "b"] {
        let repo = prepared();
        let argv = ["nextest", subcommand, "--target-dir", "elsewhere"];
        let built = try_record(&repo, "cargo", &argv, None);
        assert_eq!(built.status.code(), Some(1), "{subcommand}: {built:?}");
        assert!(
            String::from_utf8_lossy(&built.stderr).contains("--target-dir"),
            "{subcommand}: {built:?}"
        );

        let repo = prepared();
        let argv = ["nextest", subcommand, "--manifest-path", "rust/Cargo.toml"];
        record_from(&repo, ".", &argv);
        let output = audit_recorded(&repo);
        assert!(output.status.success(), "{subcommand}: {output:?}");
    }
}
