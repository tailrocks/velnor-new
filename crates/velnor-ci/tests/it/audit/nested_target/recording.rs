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
                "#!/bin/sh\n[ \"$1\" = metadata ] && exec \"{}\" \"$@\"\nexit 0\n",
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
    record_with(repo, program, args, ("CARGO_TARGET_DIR", target_dir))
}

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

pub(in crate::audit) fn try_run(repo: &Repo, args: &[&str]) -> Output {
    drivers(repo);
    fs::create_dir_all(repo.root().join("runner-temp"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    command(env!("CARGO_BIN_EXE_velnor-ci"))
        .current_dir(repo.root().join("rust"))
        .env("RUNNER_TEMP", repo.root().join("runner-temp"))
        .args(["run", "--"])
        .arg(repo.root().join("driver/cargo"))
        .args(args)
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"))
}

pub(in crate::audit) fn refused_by_build_or_audit(repo: &Repo, named: &str) {
    let built = try_record(repo, "cargo-nextest", &["nextest", "run"], None);
    if built.status.success() {
        super::refused(repo, named);
    } else {
        assert!(
            String::from_utf8_lossy(&built.stderr).contains(named),
            "{named}: {built:?}"
        );
        assert!(
            !repo.root().join(".velnor/rust-inputs.lock").exists(),
            "{named}: a lock was written"
        );
    }
}
