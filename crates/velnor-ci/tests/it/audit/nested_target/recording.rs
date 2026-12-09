// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Output;

use super::super::command;
use crate::io::Repo;
use velnor_test_support::real_cargo_str;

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
pub(in crate::audit) fn try_record(
    repo: &Repo,
    program: &str,
    args: &[&str],
    target_dir: Option<&str>,
) -> Output {
    record_with(repo, program, args, ("CARGO_TARGET_DIR", target_dir))
}

/// A test run whose target directory comes only from `CARGO_BUILD_TARGET_DIR`.
pub(in crate::audit) fn try_record_in(repo: &Repo, target_dir: &str) -> Output {
    let args = ["nextest", "run"];
    record_with(
        repo,
        "cargo-nextest",
        &args,
        ("CARGO_BUILD_TARGET_DIR", Some(target_dir)),
    )
}

fn record_with(
    repo: &Repo,
    program: &str,
    args: &[&str],
    target_dir: (&str, Option<&str>),
) -> Output {
    drivers(repo);
    fs::create_dir_all(repo.root().join("runner-temp"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let mut build = command(env!("CARGO_BIN_EXE_velnor-ci"));
    if let (variable, Some(dir)) = target_dir {
        build.env(variable, dir);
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

pub(in crate::audit) fn record(
    repo: &Repo,
    program: &str,
    args: &[&str],
    target_dir: Option<&str>,
) {
    let built = try_record(repo, program, args, target_dir);
    assert!(built.status.success(), "{built:?}");
}

pub(in crate::audit) fn record_test_run(repo: &Repo) {
    record(repo, "cargo-nextest", &["nextest", "run"], None);
}
