// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::tools_verify::{Job, job};
use crate::tools_verify_record::{recorded_digest, step_output};

const STAGE: &str = velnor_model::TOOLS_STAGE_DIR;
const KEY: &str = "velnor-tools-Linux-X64-mise2026.11.10-abc123";

fn stage(job: &Job) -> PathBuf {
    job.root.join(STAGE)
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap_or(path)).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(path, text).unwrap_or_else(|e| unreachable!("{e}"));
}

fn tools_local(job: &Job, home: &Path, temp: &Path, verb: &str, store: &Path) -> Output {
    let event = job.root.join("event.json");
    fs::write(&event, r#"{"repository":{"default_branch":"main"}}"#)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .env_clear()
        .args(["tools-local", verb])
        .args(if verb == "clear" {
            Vec::new()
        } else {
            vec!["--key", KEY]
        })
        .env("HOME", home)
        .env("RUNNER_TEMP", temp)
        .env("GITHUB_OUTPUT", job.root.join("restore-output"))
        .env("GITHUB_EVENT_NAME", "push")
        .env("GITHUB_EVENT_PATH", &event)
        .env("GITHUB_REF", "refs/heads/main")
        .env("GITHUB_REF_PROTECTED", "true")
        .env("VELNOR_MBX_SHARED_DIR", store)
        .env("VELNOR_MBX_SEED_DIR", store);
    command.output().unwrap_or_else(|e| unreachable!("{e}"))
}

fn restored_state(job: &Job) -> String {
    let anchor = recorded_digest(&step_output(job, "record", &[]));
    let staged = stage(job);
    fs::remove_dir_all(&staged).ok();
    fs::create_dir_all(staged.parent().unwrap_or(&staged)).unwrap_or_else(|e| unreachable!("{e}"));
    fs::rename(job.home.join(".cargo/bin"), &staged).unwrap_or_else(|e| unreachable!("{e}"));
    anchor
}

#[test]
fn a_node_store_restore_stages_the_proxies_and_never_writes_them_under_home() {
    let job = job("tools-stage-restore");
    let store = job.root.join("store");
    fs::create_dir_all(&store).unwrap_or_else(|e| unreachable!("{e}"));
    let saved = tools_local(&job, &job.home, &job.root, "save", &store);
    assert!(saved.status.success(), "{saved:?}");
    let fresh = job.root.join("fresh");
    let temp = job.root.join("temp");
    for dir in [&fresh, &temp] {
        fs::create_dir_all(dir).unwrap_or_else(|e| unreachable!("{e}"));
    }
    let restored = tools_local(&job, &fresh, &temp, "restore", &store);
    assert!(restored.status.success(), "{restored:?}");
    assert!(
        !fresh.join(".cargo/bin").exists(),
        "the proxies are on PATH before the check"
    );
    assert!(fresh.join(".rustup").exists());
    let staged = temp.join(STAGE).join("cargo");
    assert_eq!(
        fs::read_to_string(&staged).unwrap_or_default(),
        "cargo proxy"
    );
    let mode = fs::metadata(&staged).map_or(0, |m| m.permissions().mode() & 0o777);
    assert_eq!(mode, 0o755);
}

#[test]
fn a_clear_removes_the_stage_with_the_tool_directories() {
    let job = job("tools-stage-clear");
    write(&stage(&job).join("bash"), "poisoned");
    let store = job.root.join("store");
    fs::create_dir_all(&store).unwrap_or_else(|e| unreachable!("{e}"));
    let cleared = tools_local(&job, &job.home, &job.root, "clear", &store);
    assert!(cleared.status.success(), "{cleared:?}");
    assert!(!stage(&job).exists());
    assert!(!job.home.join(".rustup").exists());
}

#[test]
fn a_trusted_record_stages_a_copy_of_the_live_proxies_for_the_cache_save() {
    let job = job("tools-stage-record");
    step_output(&job, "record", &[]);
    assert_eq!(
        fs::read_to_string(stage(&job).join("cargo")).unwrap_or_default(),
        "cargo proxy"
    );
    assert!(job.home.join(".cargo/bin/cargo").is_file());
}

#[test]
fn a_check_moves_the_staged_proxies_into_home_only_when_verified() {
    let job = job("tools-stage-promote");
    let anchor = restored_state(&job);
    assert!(!job.home.join(".cargo/bin").exists());
    let out = step_output(&job, "check", &[("VELNOR_TOOLS_ANCHOR", &anchor)]);
    assert!(out.contains("verified=true"), "{out}");
    assert_eq!(
        fs::read_to_string(job.home.join(".cargo/bin/cargo")).unwrap_or_default(),
        "cargo proxy"
    );
    assert!(!stage(&job).exists());
}

#[test]
fn a_mismatch_deletes_the_stage_and_never_touches_the_images_own_cargo_bin() {
    let job = job("tools-stage-mismatch");
    let anchor = restored_state(&job);
    write(&stage(&job).join("cargo"), "tampered");
    write(&stage(&job).join("bash"), "poisoned");
    write(&job.home.join(".cargo/bin/bash"), "the image's bash");
    let out = step_output(&job, "check", &[("VELNOR_TOOLS_ANCHOR", &anchor)]);
    assert!(out.contains("verified=false"), "{out}");
    assert!(!stage(&job).exists());
    assert_eq!(
        fs::read_to_string(job.home.join(".cargo/bin/bash")).unwrap_or_default(),
        "the image's bash"
    );
    assert!(!job.home.join(".cargo/bin/cargo").exists());
    assert!(!job.home.join(".rustup").exists());
}

#[test]
fn an_unreadable_stage_is_deleted_and_home_cargo_bin_is_not_created() {
    let job = job("tools-stage-fifo");
    let anchor = restored_state(&job);
    let fifo = stage(&job).join("fifo");
    let status = Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(status.success());
    let out = step_output(&job, "check", &[("VELNOR_TOOLS_ANCHOR", &anchor)]);
    assert!(out.contains("verified=false"), "{out}");
    assert!(!stage(&job).exists());
    assert!(!job.home.join(".cargo/bin").exists());
}

#[test]
fn a_symlinked_stage_parent_fails_the_check_and_the_restore_does_not_follow_it() {
    let job = job("tools-stage-parent");
    let anchor = recorded_digest(&step_output(&job, "record", &[]));
    let outside = job.root.join("outside");
    fs::create_dir_all(&outside).unwrap_or_else(|e| unreachable!("{e}"));
    fs::remove_dir_all(job.root.join("velnor-tools")).ok();
    symlink(&outside, job.root.join("velnor-tools")).unwrap_or_else(|e| unreachable!("{e}"));
    let output = job.root.join("github-output");
    let checked = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .env_clear()
        .args(["tools-verify", "check"])
        .env("HOME", &job.home)
        .env("RUNNER_TEMP", &job.root)
        .env("GITHUB_OUTPUT", &output)
        .env("VELNOR_TOOLS_ANCHOR", &anchor)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(!checked.status.success(), "{checked:?}");
    assert!(String::from_utf8_lossy(&checked.stderr).contains("symlinked"));
    assert!(!outside.join("cargo-bin").exists());
}
