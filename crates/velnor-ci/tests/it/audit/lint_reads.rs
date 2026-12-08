// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::io::Repo;
use velnor_ci::io::MAX_LINT_READS_BYTES;

use super::{own_units, unit, velnor_ci, workspace_below_the_root};

const RUN_ID: &str = "47937778185";
const RUN_ATTEMPT: &str = "2";
const REPOSITORY: &str = "tailrocks/audit-fixture";
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn the_lint_manifest_credits_a_clippy_only_read_in_the_test_job_audit() {
    let (repo, manifest) = manifest_fixture();
    let stale = audit_with(&repo, "rust", None, RUN_ID);
    assert_eq!(stale.status.code(), Some(1), "{stale:?}");
    assert!(
        String::from_utf8_lossy(&stale.stderr).contains("lines nothing reads"),
        "{stale:?}"
    );
    assert!(
        String::from_utf8_lossy(&stale.stderr).contains("shared/clippy-only.txt"),
        "{stale:?}"
    );

    let current = audit_with(&repo, "rust", Some(&manifest), RUN_ID);
    assert!(current.status.success(), "{current:?}");
}

#[test]
fn a_selective_rerun_accepts_the_previous_attempt_manifest() {
    let (repo, manifest) = manifest_fixture();
    let valid = fs::read(&manifest).unwrap_or_else(|error| unreachable!("{error}"));
    write_field(
        &manifest,
        &valid,
        "run_attempt",
        serde_json::Value::String("1".to_owned()),
    );
    let accepted = audit_with(&repo, "rust", Some(&manifest), RUN_ID);
    assert!(accepted.status.success(), "{accepted:?}");
}

#[test]
fn the_downloaded_manifest_with_the_highest_attempt_is_selected() {
    let (repo, manifest) = manifest_fixture();
    let valid = fs::read(&manifest).unwrap_or_else(|error| unreachable!("{error}"));
    let download = repo.root().join("downloaded-lint-reads");
    let previous = download.join("velnor-input-reads-rust-a1");
    let current = download.join("velnor-input-reads-rust-a2");
    fs::create_dir_all(&previous).unwrap_or_else(|error| unreachable!("{error}"));
    fs::create_dir_all(&current).unwrap_or_else(|error| unreachable!("{error}"));
    let previous_manifest = previous.join("velnor-lint-reads.json");
    let current_manifest = current.join("velnor-lint-reads.json");
    fs::write(&previous_manifest, &valid).unwrap_or_else(|error| unreachable!("{error}"));
    write_field(
        &previous_manifest,
        &valid,
        "reads",
        serde_json::Value::String(String::new()),
    );
    let previous_bytes =
        fs::read(&previous_manifest).unwrap_or_else(|error| unreachable!("{error}"));
    write_field(
        &previous_manifest,
        &previous_bytes,
        "run_attempt",
        serde_json::Value::String("1".to_owned()),
    );
    fs::copy(&manifest, &current_manifest).unwrap_or_else(|error| unreachable!("{error}"));
    let accepted = audit_with(&repo, "rust", Some(&download), RUN_ID);
    assert!(accepted.status.success(), "{accepted:?}");
}

#[test]
fn the_lint_manifest_is_required_valid_and_bound_to_its_run_and_root() {
    let (repo, manifest) = manifest_fixture();
    let missing = repo.root().join("missing-lint-reads.json");
    assert_manifest_failure(&audit_with(&repo, "rust", Some(&missing), RUN_ID));

    let valid = fs::read(&manifest).unwrap_or_else(|error| unreachable!("{error}"));
    fs::write(&manifest, b"{").unwrap_or_else(|error| unreachable!("{error}"));
    assert_manifest_failure(&audit_with(&repo, "rust", Some(&manifest), RUN_ID));

    fs::write(&manifest, &valid).unwrap_or_else(|error| unreachable!("{error}"));
    assert_manifest_failure(&audit_with(&repo, "rust", Some(&manifest), "47937778186"));

    for (field, value) in [
        (
            "head",
            serde_json::Value::String("abcdef0123456789abcdef0123456789abcdef01".to_owned()),
        ),
        ("root", serde_json::Value::String(".".to_owned())),
        (
            "repository",
            serde_json::Value::String("other/repository".to_owned()),
        ),
        ("run_attempt", serde_json::Value::String("3".to_owned())),
        ("format_version", serde_json::Value::from(999)),
    ] {
        write_field(&manifest, &valid, field, value);
        assert_manifest_failure(&audit_with(&repo, "rust", Some(&manifest), RUN_ID));
    }
}

#[test]
fn the_lint_manifest_accepts_the_limit_and_rejects_one_byte_over() {
    let (repo, manifest) = manifest_fixture();
    let valid = fs::read(&manifest).unwrap_or_else(|error| unreachable!("{error}"));
    let mut at_limit = valid.clone();
    at_limit.resize(MAX_LINT_READS_BYTES, b' ');
    fs::write(&manifest, at_limit).unwrap_or_else(|error| unreachable!("{error}"));
    let accepted = audit_with(&repo, "rust", Some(&manifest), RUN_ID);
    assert!(accepted.status.success(), "{accepted:?}");

    let mut over_limit = valid;
    over_limit.resize(MAX_LINT_READS_BYTES + 1, b' ');
    fs::write(&manifest, over_limit).unwrap_or_else(|error| unreachable!("{error}"));
    let rejected = audit_with(&repo, "rust", Some(&manifest), RUN_ID);
    assert_manifest_failure(&rejected);
    assert!(
        String::from_utf8_lossy(&rejected.stderr)
            .contains(&format!("{MAX_LINT_READS_BYTES} byte limit")),
        "{rejected:?}"
    );
}

fn manifest_fixture() -> (Repo, PathBuf) {
    let repo = workspace_below_the_root();
    let target = "rust/target/debug";
    own_units(&repo, target, &[]);
    unit(&repo, "shared/clippy-only.txt", "");
    repo.git(&["add", "--all"]);
    let app = format!("{target}/deps/app-f000000000000001.d");
    unit(
        &repo,
        &app,
        "out.d: app/src/lib.rs ../shared/clippy-only.txt\n",
    );
    let written = super::audit(&repo, &["--write"]);
    assert!(written.status.success(), "{written:?}");
    repo.git(&["add", "--all"]);

    let manifest = repo.root().join("lint-reads.json");
    let exported = export(&repo, "rust", &manifest);
    assert!(exported.status.success(), "{exported:?}");
    unit(&repo, &app, "out.d: app/src/lib.rs\n");
    (repo, manifest)
}

fn export(repo: &Repo, root: &str, output: &Path) -> Output {
    with_identity(velnor_ci())
        .current_dir(repo.root())
        .args(["inputs", "reads", "export", "--root", root, "--out"])
        .arg(output)
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"))
}

fn audit_with(repo: &Repo, root: &str, manifest: Option<&Path>, run_id: &str) -> Output {
    let mut command = with_identity(velnor_ci());
    command
        .current_dir(repo.root())
        .args(["inputs", "audit", "--root", root]);
    if let Some(manifest) = manifest {
        command.arg("--lint-reads").arg(manifest);
    }
    command
        .env("GITHUB_RUN_ID", run_id)
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"))
}

fn with_identity(mut command: Command) -> Command {
    command
        .env("GITHUB_REPOSITORY", REPOSITORY)
        .env("GITHUB_RUN_ID", RUN_ID)
        .env("GITHUB_RUN_ATTEMPT", RUN_ATTEMPT)
        .env("GITHUB_SHA", HEAD);
    command
}

fn write_field(path: &Path, valid: &[u8], field: &str, value: serde_json::Value) {
    let mut manifest: serde_json::Value =
        serde_json::from_slice(valid).unwrap_or_else(|error| unreachable!("{error}"));
    manifest[field] = value;
    let bytes = serde_json::to_vec(&manifest).unwrap_or_else(|error| unreachable!("{error}"));
    fs::write(path, bytes).unwrap_or_else(|error| unreachable!("{error}"));
}

fn assert_manifest_failure(output: &Output) {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("lint-reads"),
        "{output:?}"
    );
}
