// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use crate::tools_verify::{Job, discarded, job, recorded, restore_began, rustc};

const REPO: &str = "tailrocks/velnor-new";

fn run_verb(job: &Job, verb: &str, anchor: &str, env: &[(&str, &str)]) -> String {
    let event = job.root.join("event.json");
    fs::write(&event, r#"{"repository":{"default_branch":"main"}}"#).unwrap_or_default();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    let no_tools = job.root.join("no-tools");
    fs::create_dir_all(&no_tools).unwrap_or_default();
    command
        .env_clear()
        .current_dir(&job.root)
        .env("PATH", &no_tools)
        .args(["tools-verify", verb])
        .env("HOME", &job.home)
        .env("RUNNER_TEMP", &job.root)
        .env("GITHUB_OUTPUT", job.root.join("github-output"))
        .env("GITHUB_EVENT_NAME", "push")
        .env("GITHUB_EVENT_PATH", &event)
        .env("GITHUB_REF", "refs/heads/main")
        .env("GITHUB_REPOSITORY", "tailrocks/velnor-new")
        .env("VELNOR_TOOLS_ANCHOR", anchor);
    for (name, value) in env {
        command.env(name, value);
    }
    let run = command.output().unwrap_or_else(|e| unreachable!("{e}"));
    assert!(run.status.success(), "{run:?}");
    String::from_utf8_lossy(&run.stdout).into_owned()
}

pub(crate) fn check_stdout(job: &Job, anchor: &str, env: &[(&str, &str)]) -> String {
    run_verb(job, "check", anchor, env)
}

fn delete_entry(key: &str) -> String {
    format!("cache delete-entry --repo '{REPO}' --key '{key}' --ref 'refs/heads/main'")
}

#[test]
fn a_poisoned_restore_names_its_cache_entry_and_the_command_that_deletes_it_by_id() {
    let job = job("tools-verify-named-key");
    let anchor = recorded(&job);
    restore_began(&job);
    fs::write(rustc(&job), "evil binary!").unwrap_or_else(|e| unreachable!("{e}"));
    let stdout = check_stdout(
        &job,
        &anchor,
        &[("VELNOR_TOOLS_CACHE_KEY", "velnor-tools-abc123")],
    );
    assert!(stdout.contains("::notice::"), "{stdout}");
    assert!(
        stdout.contains(&delete_entry("velnor-tools-abc123")),
        "{stdout}"
    );
    assert!(!stdout.contains("gh cache delete"), "{stdout}");
    assert!(discarded(&job));
}

#[test]
fn a_poisoned_restore_without_a_restore_record_refuses_to_name_a_cache_entry() {
    let job = job("tools-verify-missing-restore-record");
    let anchor = recorded(&job);
    fs::write(rustc(&job), "evil binary!").unwrap_or_else(|e| unreachable!("{e}"));
    let stdout = check_stdout(
        &job,
        &anchor,
        &[("VELNOR_TOOLS_CACHE_KEY", "velnor-tools-abc123")],
    );
    assert!(
        stdout.contains(
            "restore-time record velnor-tools-restore-began is missing or untrustworthy; deletion is refused"
        ),
        "{stdout}"
    );
    assert!(!stdout.contains("cache delete-entry"), "{stdout}");
    assert!(discarded(&job));
}

#[test]
fn a_poisoned_restore_never_names_the_anchor_entry() {
    let job = job("tools-verify-named-anchor");
    let anchor = recorded(&job);
    restore_began(&job);
    fs::write(rustc(&job), "evil binary!").unwrap_or_else(|e| unreachable!("{e}"));
    let stdout = check_stdout(
        &job,
        &anchor,
        &[
            ("VELNOR_TOOLS_CACHE_KEY", "velnor-tools-abc123"),
            ("VELNOR_ANCHOR_CACHE_KEY", "velnor-tools-anchor-abc123"),
        ],
    );
    assert_eq!(stdout.matches("cache delete-entry").count(), 1, "{stdout}");
    assert!(
        stdout.contains(&delete_entry("velnor-tools-abc123")),
        "{stdout}"
    );
    assert!(!stdout.contains("velnor-tools-anchor-abc123"), "{stdout}");
    assert!(!stdout.contains("anchor entry"), "{stdout}");
}

#[test]
fn a_malformed_anchor_names_no_entry_because_the_next_trusted_run_records_a_new_one() {
    let job = job("tools-verify-bad-anchor");
    let stdout = check_stdout(
        &job,
        "not-a-digest",
        &[("VELNOR_ANCHOR_CACHE_KEY", "velnor-tools-anchor-abc123")],
    );
    assert!(stdout.contains("the anchor is malformed"), "{stdout}");
    assert!(!stdout.contains("cache delete-entry"), "{stdout}");
    assert!(!stdout.contains("velnor-tools-anchor-abc123"), "{stdout}");
    assert!(
        stdout.contains("The next trusted run on the default branch records a new anchor"),
        "{stdout}"
    );
    assert!(discarded(&job));
}

#[test]
fn a_malformed_anchor_read_in_the_plan_job_names_no_entry_in_the_check() {
    let job = job("tools-verify-plan-bad-anchor");
    fs::create_dir_all(job.anchor.parent().unwrap_or(&job.root))
        .unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(&job.anchor, "velnor-tools-anchor-v1 not-a-digest\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    run_verb(
        &job,
        "read",
        "",
        &[("VELNOR_ANCHOR_MATCHED", "velnor-tools-anchor-abc123")],
    );
    let read =
        fs::read_to_string(job.root.join("github-output")).unwrap_or_else(|e| unreachable!("{e}"));
    let anchor = read.trim_start_matches("anchor=").trim_end();
    fs::remove_file(&job.anchor).unwrap_or_else(|e| unreachable!("{e}"));
    for path in [".local/share/mise", ".rustup"] {
        fs::remove_dir_all(job.home.join(path)).unwrap_or_else(|e| unreachable!("{e}"));
    }
    let stdout = check_stdout(
        &job,
        anchor,
        &[("VELNOR_ANCHOR_CACHE_KEY", "velnor-tools-anchor-abc123")],
    );
    assert!(stdout.contains("the anchor is malformed"), "{stdout}");
    assert!(!stdout.contains("cache delete-entry"), "{stdout}");
    assert!(!stdout.contains("velnor-tools-anchor-abc123"), "{stdout}");
    assert!(
        stdout.contains("The next trusted run on the default branch records a new anchor"),
        "{stdout}"
    );
    assert!(discarded(&job));
}

#[test]
fn a_restored_malformed_anchor_names_no_entry_when_the_read_step_left_it_empty() {
    let job = job("tools-verify-restored-bad-anchor");
    let _ = recorded(&job);
    fs::write(&job.anchor, "velnor-tools-anchor-v1 not-a-digest\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    let stdout = check_stdout(
        &job,
        "",
        &[("VELNOR_ANCHOR_CACHE_KEY", "velnor-tools-anchor-abc123")],
    );
    assert!(stdout.contains("the anchor is malformed"), "{stdout}");
    assert!(!stdout.contains("cache delete-entry"), "{stdout}");
    assert!(discarded(&job));
}

#[test]
fn the_notice_states_the_refusal_rule_and_not_that_the_restored_entry_is_deleted() {
    let stdout = poisoned("tools-verify-named-scope", &[]);
    assert!(
        stdout.contains("it lists every ref the action can have read"),
        "{stdout}"
    );
    assert!(
        stdout.contains("refuses, printing nothing to delete, when the first ref no longer holds it (another job of this run or you may have deleted the entry already; if so, stop), when that ref has more than one entry, when a later ref holds the key under a different version"),
        "{stdout}"
    );
    assert!(stdout.contains("It deletes nothing itself"), "{stdout}");
}

#[test]
fn the_notice_names_the_window_where_a_first_ref_entry_of_another_version_resolves() {
    let stdout = poisoned("tools-verify-version-window", &[]);
    assert!(
        stdout.contains(
            "The restore step reports neither the ref nor the version, so when the entry this run restored from a later ref has been deleted or evicted since and the first ref still holds an older entry under another version, step 1 resolves that older entry, which this run never restored: compare the version it prints with the one your jobs use before step 2, and note that a wrong delete costs one cold install"
        ),
        "{stdout}"
    );
}

#[test]
fn the_notice_says_which_velnor_ci_to_install_before_the_command() {
    let stdout = poisoned("tools-verify-named-install", &[]);
    let requirement = stdout
        .find("needs velnor-ci 0.1.128 or newer")
        .unwrap_or_else(|| unreachable!("{stdout}"));
    let command = stdout
        .find("GITHUB_API_URL=")
        .unwrap_or_else(|| unreachable!("{stdout}"));
    assert!(requirement < command, "{stdout}");
    assert!(
        stdout.contains(
            "https://github.com/tailrocks/velnor-new/releases (tag tools-v0.1.128 or newer)"
        ),
        "{stdout}"
    );
    assert!(!stdout.contains("SSL_CERT_FILE"), "{stdout}");
}

#[test]
fn a_private_enterprise_host_is_told_how_to_trust_its_certificate() {
    let stdout = poisoned(
        "tools-verify-named-trust",
        &[("GITHUB_SERVER_URL", "https://ghe.example.com")],
    );
    assert!(
        stdout.contains(
            "If the certificate of 'ghe.example.com' is signed by a private CA, set SSL_CERT_FILE to a PEM bundle that holds it"
        ),
        "{stdout}"
    );
}

#[test]
fn a_restore_on_github_enterprise_names_the_host_and_its_api() {
    let job = job("tools-verify-named-host");
    let anchor = recorded(&job);
    restore_began(&job);
    fs::write(rustc(&job), "evil binary!").unwrap_or_else(|e| unreachable!("{e}"));
    let stdout = check_stdout(
        &job,
        &anchor,
        &[
            ("VELNOR_TOOLS_CACHE_KEY", "velnor-tools-abc123"),
            ("GITHUB_SERVER_URL", "https://ghe.example.com/"),
        ],
    );
    assert!(
        stdout.contains("GITHUB_API_URL='https://ghe.example.com/api/v3'"),
        "{stdout}"
    );
    assert!(
        stdout.contains("gh auth token --hostname 'ghe.example.com'"),
        "{stdout}"
    );
}

#[test]
fn the_runner_api_url_is_used_as_given() {
    let job = job("tools-verify-named-api");
    let anchor = recorded(&job);
    restore_began(&job);
    fs::write(rustc(&job), "evil binary!").unwrap_or_else(|e| unreachable!("{e}"));
    let stdout = check_stdout(
        &job,
        &anchor,
        &[
            ("VELNOR_TOOLS_CACHE_KEY", "velnor-tools-abc123"),
            ("GITHUB_SERVER_URL", "https://ghe.example.com"),
            ("GITHUB_API_URL", "https://ghe.example.com/custom/api"),
        ],
    );
    assert!(
        stdout.contains("GITHUB_API_URL='https://ghe.example.com/custom/api'"),
        "{stdout}"
    );
}

#[test]
fn a_restore_without_a_server_url_names_github_com_so_gh_host_cannot_redirect_the_delete() {
    let job = job("tools-verify-named-github-com");
    let anchor = recorded(&job);
    restore_began(&job);
    fs::write(rustc(&job), "evil binary!").unwrap_or_else(|e| unreachable!("{e}"));
    let stdout = check_stdout(
        &job,
        &anchor,
        &[("VELNOR_TOOLS_CACHE_KEY", "velnor-tools-abc123")],
    );
    assert!(
        stdout.contains("GITHUB_API_URL='https://api.github.com'"),
        "{stdout}"
    );
    assert!(
        stdout.contains("gh auth token --hostname 'github.com'"),
        "{stdout}"
    );
}

#[test]
fn a_restore_from_the_node_store_names_no_cache_entry() {
    let job = job("tools-verify-named-none");
    let anchor = recorded(&job);
    fs::write(rustc(&job), "evil binary!").unwrap_or_else(|e| unreachable!("{e}"));
    let stdout = check_stdout(&job, &anchor, &[("VELNOR_TOOLS_CACHE_KEY", "")]);
    assert!(stdout.contains("discarded"), "{stdout}");
    assert!(!stdout.contains("delete-entry"), "{stdout}");
}

#[test]
fn a_hostile_cache_key_cannot_forge_a_second_workflow_command() {
    let job = job("tools-verify-hostile-key");
    let anchor = recorded(&job);
    restore_began(&job);
    fs::write(rustc(&job), "evil binary!").unwrap_or_else(|e| unreachable!("{e}"));
    let stdout = check_stdout(
        &job,
        &anchor,
        &[(
            "VELNOR_TOOLS_CACHE_KEY",
            "velnor-tools-50%\r\n::error::forged",
        )],
    );
    assert_eq!(stdout.lines().count(), 1, "{stdout:?}");
    assert!(
        stdout.contains("--key 'velnor-tools-50%25%0D%0A::error::forged' --ref"),
        "{stdout}"
    );
    assert!(!stdout.contains('\r'), "{stdout:?}");
}

fn refs_named(stdout: &str) -> Vec<String> {
    stdout
        .split("--ref '")
        .skip(1)
        .filter_map(|rest| rest.split_once('\'').map(|(name, _)| name.to_owned()))
        .collect()
}

fn poisoned(name: &str, env: &[(&str, &str)]) -> String {
    let job = job(name);
    let anchor = recorded(&job);
    restore_began(&job);
    fs::write(rustc(&job), "evil binary!").unwrap_or_else(|e| unreachable!("{e}"));
    let mut all = vec![("VELNOR_TOOLS_CACHE_KEY", "velnor-tools-abc123")];
    all.extend_from_slice(env);
    check_stdout(&job, &anchor, &all)
}

#[test]
fn a_pull_request_run_names_its_merge_ref_and_the_default_branch() {
    let stdout = poisoned(
        "tools-verify-merge-ref",
        &[
            ("GITHUB_EVENT_NAME", "pull_request"),
            ("GITHUB_REF", "refs/pull/7/merge"),
            ("GITHUB_BASE_REF", "main"),
        ],
    );
    assert_eq!(
        refs_named(&stdout),
        ["refs/pull/7/merge", "refs/heads/main"],
        "{stdout}"
    );
    assert_eq!(stdout.matches("cache delete-entry").count(), 1, "{stdout}");
}

#[test]
fn a_pull_request_into_another_branch_names_the_base_and_the_default_branch_too() {
    let stdout = poisoned(
        "tools-verify-base-ref",
        &[
            ("GITHUB_EVENT_NAME", "pull_request"),
            ("GITHUB_REF", "refs/pull/7/merge"),
            ("GITHUB_BASE_REF", "release"),
        ],
    );
    assert_eq!(
        refs_named(&stdout),
        ["refs/pull/7/merge", "refs/heads/release", "refs/heads/main"],
        "{stdout}"
    );
}

#[test]
fn a_push_to_the_default_branch_names_that_ref_once() {
    let stdout = poisoned("tools-verify-default-ref", &[]);
    assert_eq!(refs_named(&stdout), ["refs/heads/main"], "{stdout}");
}

#[test]
fn the_notice_prints_no_version() {
    let stdout = poisoned("tools-verify-no-version", &[]);
    assert!(!stdout.contains("--version"), "{stdout}");
}
