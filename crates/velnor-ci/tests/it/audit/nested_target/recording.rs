// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Output;

use super::super::command;
use crate::io::Repo;
use velnor_test_support::real_cargo_str;

fn drivers(repo: &Repo) {
    for name in ["cargo", "cargo-nextest"] {
        repo.write_unstaged(
            &format!("driver/{name}"),
            &format!(
                "#!/bin/sh\ncase \" $* \" in *\" metadata \"*) exec \"{}\" \"$@\";; esac\nexit 0\n",
                real_cargo_str()
            ),
        );
        let path = repo.root().join("driver").join(name);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|error| unreachable!("{error}"));
    }
}

pub(in crate::audit) fn try_record(
    repo: &Repo,
    program: &str,
    args: &[&str],
    target_dir: Option<&str>,
) -> Output {
    record_with(
        repo,
        "rust",
        program,
        args,
        ("CARGO_TARGET_DIR", target_dir),
    )
}

pub(in crate::audit) fn try_record_in(repo: &Repo, target_dir: &str) -> Output {
    let args = ["nextest", "run"];
    record_with(
        repo,
        "rust",
        "cargo-nextest",
        &args,
        ("CARGO_BUILD_TARGET_DIR", Some(target_dir)),
    )
}

pub(in crate::audit) fn record_from(repo: &Repo, directory: &str, args: &[&str]) {
    let target = ("CARGO_TARGET_DIR", None);
    let built = record_with(repo, directory, "cargo", args, target);
    assert!(built.status.success(), "{built:?}");
}

fn record_with(
    repo: &Repo,
    directory: &str,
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
        .current_dir(repo.root().join(directory))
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
