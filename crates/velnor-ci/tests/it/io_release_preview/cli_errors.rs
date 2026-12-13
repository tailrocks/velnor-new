// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::server::{COMMIT, GH_VERSION, MockReply, PreviewServer, TOKEN, run_ci, setup_mise_shim};
use crate::support::fresh_dir;

#[test]
fn cli_refusals_exit_nonzero_before_http() {
    let server = PreviewServer::new(true);
    let (_shim, path_env, _) = setup_mise_shim("cli-refuse");
    let work = fresh_dir("velnor-ci-preview-cli-refuse", "work");
    let version = format!("0.7.0-preview.1+{}", &COMMIT[..7]);
    let bad_commit = [
        "release",
        "preview-tag",
        "--repo",
        "acme/widget",
        "--commit=abc",
        "--version",
        &version,
        "--archive",
        "app.tar.gz",
    ];
    let bad_keep = [
        "release",
        "prune-previews",
        "--repo",
        "acme/widget",
        "--keep=0",
    ];
    let bad_keep_tag = [
        "release",
        "prune-previews",
        "--repo",
        "acme/widget",
        "--keep=1",
        "--keep-tag",
        "v1.0.0",
    ];
    let cases: Vec<(&[&str], Option<i32>)> = vec![
        (&bad_commit, Some(1)),
        (&bad_keep, Some(2)),
        (&bad_keep_tag, Some(2)),
    ];
    for (args, expected_code) in cases {
        let out = run_ci(
            work.path(),
            &path_env,
            &[
                ("GITHUB_TOKEN", TOKEN),
                ("GITHUB_API_URL", server.api()),
                ("VELNOR_GH_VERSION", GH_VERSION),
            ],
            args,
        );
        assert!(!out.success, "expected failure for {args:?}");
        if let Some(code) = expected_code {
            assert_eq!(out.code, Some(code), "args={args:?}, stderr={}", out.stderr);
        }
    }
    assert_eq!(server.requests().len(), 0);
}

#[test]
fn bad_repo_formats_are_rejected_across_preview_commands() {
    let server = PreviewServer::new(true);
    let work = fresh_dir("velnor-ci-preview-repo", "work");
    let version = format!("0.7.0-preview.1+{}", &COMMIT[..7]);
    for repo in ["acme/widget?x", "acme/..", "acme/.", "acme/widget/x"] {
        let status = run_ci(
            work.path(),
            "/usr/bin:/bin",
            &[("GITHUB_API_URL", server.api())],
            &[
                "release",
                "preview-status",
                "--repo",
                repo,
                "--commit",
                COMMIT,
                "--archive",
                "app.tar.gz",
            ],
        );
        assert_eq!(status.code, Some(2), "repo={repo}");

        let tag = run_ci(
            work.path(),
            "/usr/bin:/bin",
            &[("GITHUB_API_URL", server.api())],
            &[
                "release",
                "preview-tag",
                "--repo",
                repo,
                "--commit",
                COMMIT,
                "--version",
                &version,
                "--archive",
                "app.tar.gz",
            ],
        );
        assert_eq!(tag.code, Some(2), "repo={repo}");

        let prune = run_ci(
            work.path(),
            "/usr/bin:/bin",
            &[("GITHUB_API_URL", server.api())],
            &["release", "prune-previews", "--repo", repo, "--keep", "1"],
        );
        assert_eq!(prune.code, Some(2), "repo={repo}");
    }
    assert_eq!(server.requests().len(), 0);
}

#[test]
fn env_refusals_fail_before_http() {
    let server = PreviewServer::new(true);
    let work = fresh_dir("velnor-ci-preview-env-bad", "work");
    let status_args = [
        "release",
        "preview-status",
        "--repo",
        "acme/widget",
        "--commit",
        COMMIT,
        "--archive",
        "app.tar.gz",
    ];
    let bad_api = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[
            ("GITHUB_TOKEN", TOKEN),
            ("GITHUB_API_URL", "http://example.com"),
            ("VELNOR_GH_VERSION", GH_VERSION),
        ],
        &status_args,
    );
    assert!(!bad_api.success);
    assert!(bad_api.stderr.contains("HTTPS or loopback HTTP"));

    let empty_token = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[
            ("GITHUB_TOKEN", ""),
            ("GITHUB_API_URL", server.api()),
            ("VELNOR_GH_VERSION", GH_VERSION),
        ],
        &status_args,
    );
    assert!(!empty_token.success);

    let missing_gh_ver = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[("GITHUB_TOKEN", TOKEN), ("GITHUB_API_URL", server.api())],
        &status_args,
    );
    assert!(!missing_gh_ver.success);
    assert!(missing_gh_ver.stderr.contains("VELNOR_GH_VERSION"));
    assert_eq!(server.requests().len(), 0);
}

#[test]
fn version_commit_mismatch_fails_before_reading_token() {
    let server = PreviewServer::new(true);
    let work = fresh_dir("velnor-ci-preview-ver-sha", "work");
    let mismatch = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[("GITHUB_API_URL", server.api())],
        &[
            "release",
            "preview-tag",
            "--repo",
            "acme/widget",
            "--commit",
            COMMIT,
            "--version",
            "0.7.0-preview.1+1234567",
            "--archive",
            "app.tar.gz",
        ],
    );
    assert!(!mismatch.success);
    assert!(mismatch.stderr.contains("not of the commit"));
    assert_eq!(server.requests().len(), 0);
}

#[test]
fn non_exact_gh_version_pins_fail_before_http() {
    let server = PreviewServer::new(true);
    let work = fresh_dir("velnor-ci-preview-bad-gh-pin", "work");
    for bad_pin in ["latest", "2", "2.104"] {
        let out = run_ci(
            work.path(),
            "/usr/bin:/bin",
            &[
                ("GITHUB_TOKEN", TOKEN),
                ("GITHUB_API_URL", server.api()),
                ("VELNOR_GH_VERSION", bad_pin),
            ],
            &[
                "release",
                "preview-status",
                "--repo",
                "acme/widget",
                "--commit",
                COMMIT,
                "--archive",
                "app.tar.gz",
            ],
        );
        assert!(!out.success, "pin={bad_pin}");
        assert!(out.stderr.contains("VELNOR_GH_VERSION"), "pin={bad_pin}");
    }
    assert_eq!(server.requests().len(), 0);
}

#[test]
fn large_error_body_is_redacted_and_capped() {
    let server = PreviewServer::new(true);
    let work = fresh_dir("velnor-ci-preview-errbody", "work");
    let mut error_body = format!("EARLY_BODY {TOKEN} ");
    error_body.push_str(&"a".repeat(70_000));
    error_body.push_str("HIDDEN_PAST_64K");
    server.push(
        "GET",
        "/repos/acme/widget/releases?per_page=100&page=1",
        MockReply::raw(500, vec![], error_body.into_bytes()),
    );
    let err_run = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[
            ("GITHUB_TOKEN", TOKEN),
            ("GITHUB_API_URL", server.api()),
            ("VELNOR_GH_VERSION", GH_VERSION),
        ],
        &[
            "release",
            "preview-status",
            "--repo",
            "acme/widget",
            "--commit",
            COMMIT,
            "--archive",
            "app.tar.gz",
        ],
    );
    assert!(!err_run.success);
    assert!(err_run.stderr.contains("EARLY_BODY ***"));
    assert!(!err_run.stderr.contains(TOKEN));
    assert!(!err_run.stderr.contains("HIDDEN_PAST_64K"));
}
