// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use velnor_test_support::real_cargo_str;

use super::trusted::{CREDITED, lock_text};
use super::{DEBUG, SCRIPTS, prepared, quiet_workspace, record};
use crate::io::Repo;

use super::super::{own_units, unit, velnor_ci};

pub(super) fn auditing(repo: &Repo) -> Command {
    let mut command = velnor_ci();
    velnor_test_support::ci_safe_cargo_env(&mut command);
    command
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root().join("runner-temp"))
        .args(["inputs", "audit"]);
    command
}

pub(super) fn toolchain(program: &str) -> PathBuf {
    let home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cargo")))
        .unwrap_or_else(|| unreachable!("neither CARGO_HOME nor HOME is set"));
    let output = Command::new(home.join("bin/rustc"))
        .args(["--print", "sysroot"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(output.status.success(), "{output:?}");
    Path::new(String::from_utf8_lossy(&output.stdout).trim())
        .join("bin")
        .join(program)
}

pub(super) fn first_on_path(command: &mut Command, tools: &Repo, body: &str) {
    tools.write_unstaged("cargo", &format!("#!/bin/sh\n{body}\n"));
    fs::set_permissions(
        tools.root().join("cargo"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        [tools.root().to_path_buf()]
            .into_iter()
            .chain(std::env::split_paths(&path)),
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    command.env("PATH", path);
}

fn git_package() -> (Repo, String, String) {
    let package = Repo::new("audit-nested-git-package");
    package.write(
        "Cargo.toml",
        "[package]\nname = \"vend\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
    );
    package.write("src/lib.rs", "");
    package.commit();
    let head = Command::new("/usr/bin/git")
        .current_dir(package.root())
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    let root = fs::canonicalize(package.root()).unwrap_or_else(|error| unreachable!("{error}"));
    let url = format!("file://{}", root.display());
    let commit = String::from_utf8_lossy(&head.stdout).trim().to_owned();
    (package, url, commit)
}

#[test]
fn the_audit_fetches_a_locked_package_that_the_job_does_not_hold() {
    let repo = prepared();
    record(&repo, "cargo", &["test"], None);
    let (_package, url, commit) = git_package();
    unit(
        &repo,
        "rust/lib/Cargo.toml",
        &format!(
            "[package]\nname = \"lib\"\nedition = \"2024\"\n\n[dependencies]\nvend = {{ git = \"{url}\" }}\n"
        ),
    );
    unit(
        &repo,
        "rust/Cargo.lock",
        &format!(
            "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.0.0\"\n\n[[package]]\nname = \"lib\"\nversion = \"0.0.0\"\ndependencies = [\n \"vend\",\n]\n\n[[package]]\nname = \"macros\"\nversion = \"0.0.0\"\n\n[[package]]\nname = \"vend\"\nversion = \"1.0.0\"\nsource = \"git+{url}#{commit}\"\n"
        ),
    );
    repo.git(&["add", "--all"]);
    let home = Repo::empty("audit-nested-empty-cargo-home");
    let tools = Repo::empty("audit-nested-isolated-cargo");
    let mut command = auditing(&repo);
    first_on_path(
        &mut command,
        &tools,
        &format!(
            "unset CARGO_NET_OFFLINE CARGO_NET_GIT_FETCH_WITH_CLI RUSTC_WRAPPER\nexport CARGO_HOME='{home}' RUSTC='{rustc}'\nexec '{cargo}' \"$@\"",
            home = home.root().display(),
            rustc = toolchain("rustc").display(),
            cargo = toolchain("cargo").display()
        ),
    );

    let output = command
        .arg("--write")
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));

    assert!(output.status.success(), "{output:?}");
    let written = lock_text(&repo);
    assert!(written.contains(CREDITED), "{written}");
    assert!(
        home.root().join("git/db").is_dir(),
        "the fetch left the scratch Cargo home"
    );
}

#[test]
fn the_copy_of_the_index_is_private_to_the_job_and_is_removed() {
    let repo = prepared();
    record(&repo, "cargo", &["test"], None);
    let tools = Repo::empty("audit-nested-watching-cargo");
    let seen = tools.root().join("seen");
    let mut command = auditing(&repo);
    first_on_path(
        &mut command,
        &tools,
        &format!(
            "case \"$PWD\" in */velnor-nested-*) pwd -P >> '{seen}'; /bin/ls -ld \"${{PWD%/src/*}}\" >> '{seen}';; esac\nexec '{cargo}' \"$@\"",
            seen = seen.display(),
            cargo = real_cargo_str()
        ),
    );

    let output = command
        .arg("--write")
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));

    assert!(output.status.success(), "{output:?}");
    let temp = fs::canonicalize(repo.root().join("runner-temp"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let seen = fs::read_to_string(seen).unwrap_or_else(|error| unreachable!("{error}"));
    let mut lines = seen.lines();
    let directory = lines.next().unwrap_or_default();
    assert!(
        directory.starts_with(&format!("{}/velnor-nested-", temp.display()))
            && directory.ends_with("/src/rust"),
        "{seen}"
    );
    let mode = lines.next().unwrap_or_default();
    assert!(mode.starts_with("drwx------"), "{seen}");
    let left: Vec<String> = fs::read_dir(temp)
        .unwrap_or_else(|error| unreachable!("{error}"))
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("velnor-nested-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_stale_lock_names_the_local_recipe_only_when_a_nested_target_is_declared() {
    let declared = prepared();
    record(&declared, "cargo", &["test"], None);
    let undeclared = quiet_workspace();
    own_units(&undeclared, DEBUG, SCRIPTS);

    for (repo, wanted) in [(declared, true), (undeclared, false)] {
        unit(&repo, ".velnor/rust-inputs.lock", "shared/old.txt\tapp\n");
        repo.git(&["add", "--all"]);
        let output = auditing(&repo)
            .output()
            .unwrap_or_else(|error| unreachable!("{error}"));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("is stale"), "{output:?}");
        for phrase in [
            "set RUNNER_TEMP",
            "velnor-ci inputs build -- cargo nextest run",
        ] {
            assert_eq!(stderr.contains(phrase), wanted, "{phrase}: {output:?}");
        }
    }
}
