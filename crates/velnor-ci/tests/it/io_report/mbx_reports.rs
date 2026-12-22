// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{Repo, ResultTest, fixture, read};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use velnor_ci::mbx_report::reports_session;
use velnor_ci::report::LaneMetrics;
use velnor_ci::waste_evidence::MbxSession;

pub(super) const SWITCH: &str = "VELNOR_MBX_REPORTS";
const FAKE_CARGO: &str = "#!/bin/sh\nprintf '%s\\n' \"$FAKE_MBX_STDERR\" >&2\nif [ -n \"$MBX_STATS_REPORT\" ] && [ -n \"$FAKE_MBX_REPORT\" ] && [ -z \"$MBX_SOCKET\" ]; then printf '%s' \"$FAKE_MBX_REPORT\" > \"$MBX_STATS_REPORT\"; fi\n";

pub(super) fn report_json(version: u64, hits: u64, misses: u64, unconsulted: u64) -> String {
    format!(
        r#"{{"version":{version},"session_duration_ns":27145500,"wrapper_phases_ns":{{}},"lookups":{},"hits":{hits},"misses":{misses},"unconsulted":{unconsulted},"bypasses":{{}},"downloaded_bytes":0,"uploaded_bytes":0,"stored_bytes":0,"remote_failures":0}}"#,
        hits + misses
    )
}

pub(super) fn cargo(repo: &Repo, subcommand: &str, report: &str, stderr: &str) -> ResultTest {
    cargo_with(repo, subcommand, report, stderr, None, true, None)
}

pub(super) fn cargo_with(
    repo: &Repo,
    subcommand: &str,
    report: &str,
    stderr: &str,
    inherited: Option<&std::path::Path>,
    enabled: bool,
    socket: Option<&std::path::Path>,
) -> ResultTest {
    let output =
        cargo_command(repo, subcommand, report, stderr, inherited, enabled, socket)?.output()?;
    assert!(output.status.success(), "{output:?}");
    Ok(())
}

pub(super) fn cargo_command(
    repo: &Repo,
    subcommand: &str,
    report: &str,
    stderr: &str,
    inherited: Option<&std::path::Path>,
    enabled: bool,
    socket: Option<&std::path::Path>,
) -> Result<Command, Box<dyn std::error::Error>> {
    let bin = repo.root().join("fake-bin");
    let cargo = bin.join("cargo");
    if !cargo.exists() {
        fs::create_dir_all(&bin)?;
        fs::write(&cargo, FAKE_CARGO)?;
        fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755))?;
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .args(["run", "--", cargo.to_str().ok_or("path")?, subcommand])
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .env(SWITCH, if enabled { "true" } else { "false" })
        .env("FAKE_MBX_REPORT", report)
        .env("FAKE_MBX_STDERR", stderr)
        .env_remove("MBX_STATS_REPORT")
        .env_remove("MBX_SOCKET");
    if let Some(path) = inherited {
        command.env("MBX_STATS_REPORT", path);
    }
    if let Some(socket) = socket {
        command.env("MBX_SOCKET", socket);
    }
    Ok(command)
}

pub(super) fn report(repo: &Repo) -> Result<LaneMetrics, Box<dyn std::error::Error>> {
    Ok(report_with_stderr(repo)?.0)
}

fn report_with_stderr(repo: &Repo) -> Result<(LaneMetrics, String), Box<dyn std::error::Error>> {
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .arg("report")
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .env("GITHUB_JOB", "rust")
        .env(SWITCH, "true")
        .env("VELNOR_REPORT_CACHES", "[]")
        .env("VELNOR_REPORT_STEPS", "{}")
        .env_remove("GITHUB_TOKEN")
        .env_remove("MBX_CACHE_DIR")
        .env_remove("MBX_STATS_REPORT")
        .output()?;
    assert!(output.status.success(), "{output:?}");
    Ok((read(repo), String::from_utf8(output.stderr)?))
}

pub(super) const fn session(hits: u64, misses: u64, not_looked_up: u64) -> MbxSession {
    MbxSession {
        hits,
        misses,
        not_looked_up,
        bypassed: 0,
        verifications: None,
        bypasses: BTreeMap::new(),
        compiler: BTreeMap::new(),
        probe_only: false,
    }
}

#[test]
fn every_cargo_session_in_a_job_keeps_its_own_report() -> ResultTest {
    let repo = fixture("mbx-reports-two-sessions")?;
    cargo(&repo, "build", &report_json(5, 0, 0, 1), "compiled")?;
    cargo(&repo, "check", &report_json(5, 1, 0, 0), "compiled")?;
    cargo(&repo, "build", &report_json(5, 0, 0, 0), "fresh")?;
    let metrics = report(&repo)?;
    assert_eq!(
        metrics.mbx.sessions,
        [session(0, 0, 1), session(1, 0, 0)],
        "{metrics:?}"
    );
    assert_eq!(metrics.mbx.unparsed, 0);
    assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    Ok(())
}

#[test]
fn a_report_of_an_unknown_version_is_a_warning_and_never_a_failed_check() -> ResultTest {
    let repo = fixture("mbx-reports-unknown-version")?;
    cargo(&repo, "build", &report_json(5, 2, 1, 0), "compiled")?;
    cargo(&repo, "build", &report_json(8, 4, 0, 0), "compiled")?;
    let (metrics, stderr) = report_with_stderr(&repo)?;
    assert_eq!(metrics.mbx.sessions, [session(2, 1, 0)], "{metrics:?}");
    assert_eq!(metrics.mbx.unparsed, 1);
    assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    assert!(
        metrics.diagnostics.iter().any(|line| line
            .contains("MBX stats report not read (1 report(s))")
            && line.contains("version 8")),
        "{:?}",
        metrics.diagnostics
    );
    let warnings: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("::warning::"))
        .collect();
    assert!(
        matches!(warnings.as_slice(), [line] if line.contains("version 8")),
        "{stderr}"
    );
    velnor_ci::report::check(std::slice::from_ref(&metrics))?;
    Ok(())
}

#[test]
fn a_broken_report_fails_the_check_also_beside_an_unknown_version() -> ResultTest {
    for (name, broken, reason) in [
        ("mbx-reports-not-json", "{", "not JSON"),
        (
            "mbx-reports-no-version",
            r#"{"hits":1}"#,
            "no numeric version",
        ),
        (
            "mbx-reports-no-counts",
            r#"{"version":5,"hits":1}"#,
            "without its counts",
        ),
    ] {
        let repo = fixture(name)?;
        cargo(&repo, "build", broken, "compiled")?;
        cargo(&repo, "build", &report_json(8, 4, 0, 0), "compiled")?;
        let metrics = report(&repo)?;
        assert_eq!(metrics.mbx.unparsed, 2, "{metrics:?}");
        assert!(
            velnor_ci::report::check(std::slice::from_ref(&metrics)).is_err_and(|error| {
                let error = error.to_string();
                error.contains("MBX stats report not understood (1 report(s))")
                    && error.contains(reason)
            }),
            "{metrics:?}"
        );
    }
    Ok(())
}

#[test]
fn a_command_that_runs_tests_gets_no_report_path_and_counts_from_its_summary() -> ResultTest {
    let line = "mbx[cache]: object cache: 0 hits, 7 misses; 0 B downloaded";
    let repo = fixture("mbx-reports-test-session")?;
    let inherited = repo.root().join("outer-report.json");
    cargo(&repo, "build", &report_json(5, 3, 0, 0), "reworded summary")?;
    cargo_with(
        &repo,
        "test",
        &report_json(5, 9, 9, 9),
        line,
        Some(&inherited),
        true,
        None,
    )?;
    assert!(!inherited.exists());
    let metrics = report(&repo)?;
    assert_eq!(
        metrics.mbx.sessions,
        [session(3, 0, 0), session(0, 7, 0)],
        "{metrics:?}"
    );
    assert_eq!(metrics.mbx.unparsed, 0);
    let repo = fixture("mbx-reports-text-fallback")?;
    cargo(&repo, "nextest", "", line)?;
    assert_eq!(report(&repo)?.mbx.sessions, [session(0, 7, 0)]);
    Ok(())
}

#[test]
fn a_build_that_printed_a_summary_but_wrote_no_report_is_unknown() -> ResultTest {
    let repo = fixture("mbx-reports-missing")?;
    cargo(
        &repo,
        "build",
        &report_json(5, 1, 0, 0),
        "mbx[cache]: object cache: 1 hits, 0 misses; 0 B downloaded",
    )?;
    cargo(
        &repo,
        "build",
        "",
        "mbx[cache]: object cache: 4 hits, 0 misses; 0 B downloaded",
    )?;
    let metrics = report(&repo)?;
    assert_eq!(metrics.mbx.sessions, [session(1, 0, 0)], "{metrics:?}");
    assert_eq!(metrics.mbx.unparsed, 1);
    assert!(
        metrics
            .verification_errors
            .iter()
            .any(|line| line.contains("MBX stats report missing for 1 session(s)")),
        "{:?}",
        metrics.verification_errors
    );
    Ok(())
}

#[test]
fn only_commands_that_run_no_built_code_get_a_report() {
    let argv = |words: &[&str]| {
        words
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>()
    };
    for build in [
        &["cargo", "build", "--workspace"][..],
        &["/usr/bin/cargo", "+nightly", "check"],
        &["cargo-clippy", "clippy", "--all-targets"],
        &["cargo", "doc"],
        &["cargo", "rustc", "--", "-Zfoo"],
        &["cargo", "b"],
        &["cargo", "c"],
        &["cargo", "d"],
        &["cargo", "+1.100.0", "build"],
        &["cargo", "--config", "k=v", "build"],
        &["cargo", "--config=k=v", "--config", "a=b", "check"],
        &["cargo", "-C", "dir", "build"],
        &["cargo", "-Z", "unstable-options", "build"],
        &["cargo", "-Zunstable-options", "-Cdir", "build"],
        &["cargo", "--color", "always", "build"],
        &["cargo", "--color=never", "build"],
        &["cargo", "-v", "-vv", "-q", "--quiet", "--verbose", "build"],
        &["cargo", "--frozen", "--locked", "--offline", "check"],
        &["cargo", "-qv", "build"],
        &["cargo", "-vq", "build"],
        &["cargo", "-vC", "dir", "build"],
        &["cargo", "-vCdir", "build"],
        &["cargo", "-qZ", "unstable-options", "check"],
        &[
            "cargo", "+nightly", "-Z", "x", "-C", "d", "--locked", "clippy",
        ],
    ] {
        assert!(reports_session(&argv(build)), "{build:?}");
    }
    for runs in [
        &["cargo", "test"][..],
        &["cargo", "t"],
        &["cargo", "r"],
        &["cargo", "nextest", "run"],
        &["cargo-nextest", "nextest", "run"],
        &["cargo", "run"],
        &["cargo", "bench"],
        &["cargo", "-C", "build", "test"],
        &["cargo", "--config", "build", "test"],
        &["cargo", "--config", "k=v", "test"],
        &["cargo", "-Z", "build", "run"],
        &["cargo", "--color", "build", "test"],
        &["cargo", "+build", "test"],
        &["cargo", "--unknown", "build"],
        &["cargo", "--manifest-path", "build", "test"],
        &["cargo", "-vC", "build", "test"],
        &["cargo", "-qZ", "build", "run"],
        &["cargo", "-vh", "build"],
        &["cargo", "-C"],
        &["cargo", "--config"],
        &["cargo", "--"],
        &["cargo", "--version"],
        &["cargo", "+nightly"],
        &["cargo"],
        &["mise", "exec", "--", "cargo", "build"],
        &["env", "X=1", "cargo", "build"],
        &["velnor-ci", "inputs", "build"],
        &[],
    ] {
        assert!(!reports_session(&argv(runs)), "{runs:?}");
    }
}

#[test]
fn a_build_given_a_report_path_that_left_none_is_an_error_even_alone() -> ResultTest {
    let repo = fixture("mbx-reports-alone")?;
    cargo(&repo, "build", "", "reworded summary")?;
    let metrics = report(&repo)?;
    assert!(metrics.mbx.sessions.is_empty(), "{metrics:?}");
    assert_eq!(metrics.mbx.unparsed, 1);
    assert!(
        metrics
            .verification_errors
            .iter()
            .any(|line| line.contains("MBX stats report missing for 1 session(s)")),
        "{:?}",
        metrics.verification_errors
    );
    Ok(())
}

#[test]
fn a_build_with_a_reworded_summary_and_no_report_is_an_error_beside_another_report() -> ResultTest {
    let repo = fixture("mbx-reports-reworded")?;
    cargo(&repo, "build", &report_json(5, 1, 0, 0), "compiled")?;
    cargo(&repo, "check", "", "something new about the cache")?;
    let metrics = report(&repo)?;
    assert_eq!(metrics.mbx.sessions, [session(1, 0, 0)], "{metrics:?}");
    assert_eq!(metrics.mbx.unparsed, 1);
    assert!(
        metrics
            .verification_errors
            .iter()
            .any(|line| line.contains("MBX stats report missing for 1 session(s)")),
        "{:?}",
        metrics.verification_errors
    );
    Ok(())
}

#[test]
fn a_report_of_an_unknown_version_is_one_unknown_session_not_two() -> ResultTest {
    let repo = fixture("mbx-reports-unknown-once")?;
    cargo(
        &repo,
        "build",
        &report_json(8, 4, 0, 0),
        "mbx[cache]: object cache: 4 hits, 0 misses; 0 B downloaded",
    )?;
    let metrics = report(&repo)?;
    assert!(metrics.mbx.sessions.is_empty(), "{metrics:?}");
    assert_eq!(metrics.mbx.unparsed, 1);
    assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    assert_eq!(
        metrics
            .diagnostics
            .iter()
            .filter(|line| line.contains("MBX stats report"))
            .count(),
        1,
        "{metrics:?}"
    );
    Ok(())
}

#[test]
fn with_the_switch_off_an_inherited_report_path_never_reaches_the_child() -> ResultTest {
    let repo = fixture("mbx-reports-off")?;
    let inherited = repo.root().join("outer-report.json");
    cargo_with(
        &repo,
        "build",
        &report_json(5, 1, 0, 0),
        "compiled",
        Some(&inherited),
        false,
        None,
    )?;
    assert!(!inherited.exists());
    Ok(())
}

#[test]
fn an_inputs_build_wrapper_leaves_no_orphaned_report_marker() -> ResultTest {
    let repo = fixture("mbx-reports-wrapper")?;
    cargo(&repo, "check", &report_json(5, 1, 0, 0), "compiled")?;
    let cargo = repo.root().join("fake-bin/cargo");
    Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args([
            "run",
            "--",
            env!("CARGO_BIN_EXE_velnor-ci"),
            "inputs",
            "build",
            "--",
            cargo.to_str().ok_or("path")?,
            "build",
        ])
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .env(SWITCH, "true")
        .env("FAKE_MBX_REPORT", report_json(5, 2, 0, 0))
        .env("FAKE_MBX_STDERR", "compiled")
        .env_remove("MBX_STATS_REPORT")
        .env_remove("MBX_SOCKET")
        .output()?;
    let metrics = report(&repo)?;
    assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    Ok(())
}

#[test]
fn a_non_numeric_bypass_count_is_not_understood_instead_of_zero() -> ResultTest {
    let repo = fixture("mbx-reports-text-bypass-count")?;
    let bad =
        r#"{"version":5,"hits":1,"misses":0,"unconsulted":0,"bypasses":{"cc-missing-output":"4"}}"#;
    cargo(&repo, "build", bad, "")?;
    let metrics = report(&repo)?;
    assert!(metrics.mbx.sessions.is_empty(), "{metrics:?}");
    assert_eq!(metrics.mbx.unparsed, 1, "{metrics:?}");
    assert!(
        velnor_ci::report::check(std::slice::from_ref(&metrics)).is_err_and(|error| error
            .to_string()
            .contains("MBX stats report not understood")),
        "{metrics:?}"
    );
    Ok(())
}
