// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::process::Output;
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::{
    DEBUG, NESTED_TARGET, SCRIPTS, TRIPLE, absolute, audit_recorded, declaration, markers,
    prepared, quiet_workspace, record, try_record,
};
use crate::io::Repo;

use super::super::{own_units, unit, velnor_ci};

const PROJECT: &str = "schemalane-macros";
pub(super) const CREDITED: &str = ".\tapp";

fn compiled() -> String {
    format!(
        "{NESTED_TARGET}/{TRIPLE}/debug/build/schemalane-macros-tests/f00000000000000d/out/trybuild000-f00000000000000d.d"
    )
}

pub(super) fn lock_text(repo: &Repo) -> String {
    fs::read_to_string(repo.root().join(".velnor/rust-inputs.lock")).unwrap_or_default()
}

pub(super) fn after_test(repo: &Repo) -> Output {
    record(repo, "cargo", &["test"], None);
    audit_recorded(repo)
}

pub(super) fn accepted(repo: &Repo) -> String {
    let output = after_test(repo);
    assert!(output.status.success(), "{output:?}");
    lock_text(repo)
}

pub(super) fn control() -> String {
    accepted(&prepared())
}

fn within(repo: &Repo) -> Output {
    let mut command = velnor_ci();
    command
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root().join("runner-temp"))
        .args(["inputs", "audit", "--write"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child = command
        .spawn()
        .unwrap_or_else(|error| unreachable!("{error}"));
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(child.wait_with_output());
    });
    receiver
        .recv_timeout(Duration::from_secs(60))
        .unwrap_or_else(|_| unreachable!("the audit did not finish within 60 seconds"))
        .unwrap_or_else(|error| unreachable!("{error}"))
}

fn fifo(repo: &Repo, path: &str) {
    let path = repo.root().join(path);
    fs::create_dir_all(path.parent().unwrap_or_else(|| unreachable!()))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let _ = fs::remove_file(&path);
    nix::unistd::mkfifo(&path, nix::sys::stat::Mode::S_IRWXU)
        .unwrap_or_else(|error| unreachable!("{error}"));
}

fn touch(repo: &Repo, path: &str, modified: SystemTime) {
    fs::File::options()
        .write(true)
        .open(repo.root().join(path))
        .and_then(|file| file.set_modified(modified))
        .unwrap_or_else(|error| unreachable!("{error}"));
}

pub(super) fn rejected_by_the_build(repo: &Repo, named: &[&str]) {
    let built = try_record(repo, "cargo", &["test"], None);
    assert_eq!(built.status.code(), Some(1), "not refused: {built:?}");
    let stderr = String::from_utf8_lossy(&built.stderr);
    for phrase in named {
        assert!(stderr.contains(phrase), "{phrase}: {built:?}");
    }
    assert!(
        !repo.root().join(".velnor/rust-inputs.lock").exists(),
        "a lock was written"
    );
}

pub(super) fn refused_naming(repo: &Repo, named: &[&str]) {
    let output = after_test(repo);
    assert_eq!(output.status.code(), Some(1), "not refused: {output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    for phrase in named {
        assert!(stderr.contains(phrase), "{phrase}: {output:?}");
    }
    assert!(
        !repo.root().join(".velnor/rust-inputs.lock").exists(),
        "a lock was written"
    );
}

#[test]
fn a_nested_dep_info_adds_no_read_to_the_lock() {
    let repo = prepared();
    unit(
        &repo,
        &compiled(),
        &format!(
            "{NESTED_TARGET}/x.d: {} {}\n",
            absolute(&repo, "rust/lib/src/lib.rs"),
            absolute(&repo, "shared/greeting.txt")
        ),
    );
    assert_eq!(accepted(&repo), control());
}

#[test]
fn a_deleted_nested_dep_info_still_credits_the_whole_project() {
    let repo = prepared();
    fs::remove_file(repo.root().join(compiled())).unwrap_or_else(|error| unreachable!("{error}"));
    let lock = accepted(&repo);
    assert!(lock.contains(CREDITED), "{lock}");
}

#[test]
fn a_fifo_in_place_of_the_nested_dep_info_changes_nothing() {
    let repo = prepared();
    let expected = control();
    record(&repo, "cargo", &["test"], None);
    fifo(&repo, &compiled());
    let output = within(&repo);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(lock_text(&repo), expected);
}

#[test]
fn a_hard_linked_tracked_file_in_the_nested_tree_changes_nothing() {
    let repo = prepared();
    fs::hard_link(
        repo.root().join("rust/lib/src/lib.rs"),
        repo.root().join(format!("{NESTED_TARGET}/{PROJECT}/hl.rs")),
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    unit(&repo, &compiled(), &format!("{NESTED_TARGET}/x.d: hl.rs\n"));
    let lock = accepted(&repo);
    assert!(lock.contains(CREDITED), "{lock}");
}

#[test]
fn the_mtime_of_a_nested_dep_info_changes_nothing() {
    let expected = control();
    for seconds in [946_684_800, 4_070_908_800] {
        let repo = prepared();
        touch(
            &repo,
            &compiled(),
            UNIX_EPOCH + Duration::from_secs(seconds),
        );
        assert_eq!(accepted(&repo), expected, "{seconds}");
    }
}

#[test]
fn a_nested_build_output_of_any_file_type_changes_nothing() {
    let expected = control();
    let output = format!("{NESTED_TARGET}/debug/build/lib/f00000000000000a/run/stdout");
    for kind in ["symlink", "fifo", "directory"] {
        let repo = prepared();
        unit(&repo, "elsewhere/build.rs", "fn main() {}\n");
        unit(
            &repo,
            &format!(
                "{NESTED_TARGET}/debug/build/lib/f00000000000000b/out/build_script_build-f00000000000000b.d"
            ),
            &format!("x.d: {}\n", absolute(&repo, "elsewhere/build.rs")),
        );
        unit(&repo, &output, "cargo:rerun-if-env-changed=X\n");
        record(&repo, "cargo", &["test"], None);
        let path = repo.root().join(&output);
        fs::remove_file(&path).unwrap_or_else(|error| unreachable!("{error}"));
        match kind {
            "symlink" => symlink(repo.root().join("rust/lib/src/lib.rs"), &path)
                .unwrap_or_else(|error| unreachable!("{error}")),
            "fifo" => fifo(&repo, &output),
            _ => fs::create_dir(&path).unwrap_or_else(|error| unreachable!("{error}")),
        }
        let audited = within(&repo);
        assert!(audited.status.success(), "{kind}: {audited:?}");
        assert_eq!(lock_text(&repo), expected, "{kind}");
    }
}

fn through_a_symlink(repo: &Repo) {
    own_units(repo, DEBUG, SCRIPTS);
    declaration(repo, "\"tests/trybuild\"");
    markers(repo, "elsewhere/trybuild");
    unit(
        repo,
        "elsewhere/trybuild/debug/deps/x-f00000000000000d.d",
        &format!("x.d: {}\n", absolute(repo, "rust/lib/src/lib.rs")),
    );
    fs::create_dir_all(repo.root().join("rust/target"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    symlink(
        repo.root().join("elsewhere"),
        repo.root().join("rust/target/tests"),
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
}

#[test]
fn a_nested_root_reached_through_a_symlinked_ancestor_is_refused() {
    let repo = quiet_workspace();
    through_a_symlink(&repo);
    rejected_by_the_build(&repo, &["passes through", "rust/target/tests"]);
}

#[test]
fn a_nested_root_whose_ancestor_is_a_file_is_refused() {
    let repo = quiet_workspace();
    own_units(&repo, DEBUG, SCRIPTS);
    declaration(&repo, "\"tests/trybuild\"");
    unit(&repo, "rust/target/tests", "not a directory");
    rejected_by_the_build(&repo, &["rust/target/tests"]);
}

#[test]
fn an_absent_or_symlinked_nested_manifest_or_lock_changes_nothing() {
    let expected = control();
    for (case, file) in [
        ("absent lock", "Cargo.lock"),
        ("absent manifest", "Cargo.toml"),
        ("symlinked lock", "Cargo.lock"),
        ("symlinked manifest", "Cargo.toml"),
    ] {
        let repo = prepared();
        let path = repo
            .root()
            .join(format!("{NESTED_TARGET}/{PROJECT}/{file}"));
        fs::remove_file(&path).unwrap_or_else(|error| unreachable!("{error}"));
        if case.starts_with("symlinked") {
            symlink(repo.root().join("rust/Cargo.toml"), &path)
                .unwrap_or_else(|error| unreachable!("{error}"));
        }
        assert_eq!(accepted(&repo), expected, "{case}");
    }
}

#[test]
fn an_absent_nested_lock_with_no_nested_build_output_changes_nothing() {
    let expected = control();
    let repo = prepared();
    for path in [
        format!("{NESTED_TARGET}/{PROJECT}/Cargo.lock"),
        format!("{NESTED_TARGET}/debug/build/proc-macro2/f00000000000000b/run/stdout"),
    ] {
        fs::remove_file(repo.root().join(path)).unwrap_or_else(|error| unreachable!("{error}"));
    }
    assert_eq!(accepted(&repo), expected);
}

#[test]
fn every_spelling_of_a_test_run_exempts_the_declared_root() {
    for (program, argv) in [
        ("cargo", &["--locked", "test"][..]),
        ("cargo", &["--offline", "-q", "test"]),
        ("cargo", &["t"]),
        ("cargo", &["bench"]),
        ("cargo", &["nextest", "r"]),
        ("cargo-nextest", &["nextest", "bench"]),
    ] {
        let repo = prepared();
        record(&repo, program, argv, None);
        let output = audit_recorded(&repo);
        assert!(output.status.success(), "{program} {argv:?}: {output:?}");
    }
}
