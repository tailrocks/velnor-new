// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::{Command, Output};

const VERIFIED: &str = "1111111111111111111111111111111111111111";

fn preflight_raw(extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["release", "preflight", "--repo=o/n"])
        .arg(format!("--verified-commit={VERIFIED}"))
        .args(extra)
        .env_remove("GITHUB_TOKEN")
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"))
}

fn preflight(prefix: &[&str]) -> Output {
    let mut extra = vec!["--app=velnor-release"];
    extra.extend_from_slice(prefix);
    preflight_raw(&extra)
}

fn ran_and_refused(output: &Output) -> bool {
    !output.status.success()
        && String::from_utf8_lossy(&output.stderr).contains("set GITHUB_TOKEN to a GitHub token")
}

#[test]
fn a_prefix_that_looks_like_help_still_runs_the_preflight_when_attached_to_its_option() {
    assert!(ran_and_refused(&preflight(&["--branch-prefix=-h"])));
}

#[test]
fn a_prefix_that_looks_like_help_still_runs_the_preflight_when_given_as_the_next_word() {
    assert!(ran_and_refused(&preflight(&["--branch-prefix", "-h"])));
}

#[test]
fn a_missing_app_slug_is_refused() {
    let output = preflight_raw(&["--branch-prefix=x"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("--app"),
        "{output:?}"
    );
}

#[test]
fn a_shared_bot_app_slug_is_refused() {
    for app in ["github-actions", "dependabot"] {
        let value = format!("--app={app}");
        let output = preflight_raw(&[&value, "--branch-prefix=x"]);
        assert!(!output.status.success(), "{app}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("shared bot"),
            "{app}: {output:?}"
        );
    }
}

#[test]
fn a_non_lowercase_or_malformed_app_slug_is_refused() {
    let long = "a".repeat(65);
    for app in [
        "Velnor-Release",
        "GitHub-Actions",
        "velnor_release",
        "velnor--release",
        "-velnor",
        &long,
    ] {
        let value = format!("--app={app}");
        let output = preflight_raw(&[&value, "--branch-prefix=x"]);
        assert!(!output.status.success(), "{app}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("lowercase GitHub App slug"),
            "{app}: {output:?}"
        );
    }
}
