// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use super::server::{
    COMMIT, GH_VERSION, HEAD_OTHER, MockReply, PreviewServer, TOKEN, parse_shim_calls,
    release_json, run_ci, setup_mise_shim, setup_mise_shim_with,
};
use crate::support::fresh_dir;

pub(super) fn published_preview_routes(server: &PreviewServer, version_reply: MockReply) {
    let tag = format!("preview-{COMMIT}");
    let version = format!("0.7.0-preview.3+{}", &COMMIT[..7]);
    server.sticky(
        "GET",
        "/repos/acme/widget/releases?per_page=100&page=1",
        MockReply::json(
            200,
            &json!([release_json(
                10,
                &tag,
                &version,
                false,
                true,
                "2026-01-03T00:00:00Z",
                Some("2026-01-03T00:00:00Z"),
                ("github-actions[bot]", "Bot"),
            )]),
        ),
    );
    server.sticky(
        "GET",
        "/repos/acme/widget",
        MockReply::json(200, &json!({"id": 1, "default_branch": "main"})),
    );
    server.sticky(
        "GET",
        &format!("/repos/acme/widget/git/ref/tags/{tag}"),
        MockReply::json(200, &json!({"object": {"type": "commit", "sha": COMMIT}})),
    );
    server.sticky(
        "GET",
        "/repos/acme/widget/releases/10/assets?per_page=100&page=1",
        MockReply::json(
            200,
            &json!([
                {"id": 1, "name": "app.tar.gz", "state": "uploaded"},
                {"id": 2, "name": "SHA256SUMS", "state": "uploaded"},
                {"id": 3, "name": "COMMIT", "state": "uploaded"},
                {"id": 4, "name": "VERSION", "state": "uploaded"},
            ]),
        ),
    );
    server.sticky("GET", "/repos/acme/widget/releases/assets/4", version_reply);
}

fn setup_large_page_server() -> PreviewServer {
    let server = PreviewServer::new(true);
    let padding = "x".repeat(1800);
    let items: Vec<Value> = (1..=100)
        .map(|index| {
            json!({
                "id": index,
                "tag_name": format!("v0.1.{index}"),
                "name": format!("v0.1.{index}"),
                "draft": false,
                "prerelease": false,
                "created_at": "2026-01-01T00:00:00Z",
                "published_at": "2026-01-01T00:00:00Z",
                "body": padding,
            })
        })
        .collect();
    let payload = serde_json::to_vec(&items).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(payload.len() > 180_000);
    let next_link = format!(
        "<{}/repos/acme/widget/releases?per_page=100&page=2>; rel=\"next\"",
        server.api()
    );
    server.sticky(
        "GET",
        "/repos/acme/widget/releases?per_page=100&page=1",
        MockReply::raw(
            200,
            vec![
                ("content-type".to_owned(), "application/json".to_owned()),
                ("link".to_owned(), next_link),
            ],
            payload,
        ),
    );
    server.sticky(
        "GET",
        "/repos/acme/widget/releases?per_page=100&page=2",
        MockReply::json(200, &json!([])),
    );
    server.sticky(
        "GET",
        "/repos/acme/widget",
        MockReply::json(200, &json!({"id": 1, "default_branch": "main"})),
    );
    server.sticky(
        "GET",
        "/repos/acme/widget/branches/main",
        MockReply::json(200, &json!({"name": "main", "commit": {"sha": HEAD_OTHER}})),
    );
    server.sticky(
        "GET",
        "/repos/acme/widget/git/matching-refs/tags/preview-",
        MockReply::json(200, &json!([])),
    );
    server
}

pub(super) fn run_large_release_page_is_read() {
    let server = setup_large_page_server();
    let work = fresh_dir("velnor-ci-preview-large", "work");
    let status = run_ci(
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
    assert!(status.success, "stderr={}", status.stderr);
    assert_eq!(
        status.stdout,
        format!("tag=preview-{COMMIT}\nstate=superseded\n")
    );
    assert!(
        server
            .requests()
            .iter()
            .any(|req| req.target == "/repos/acme/widget/releases?per_page=100&page=2")
    );

    let prune = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[("GITHUB_TOKEN", TOKEN), ("GITHUB_API_URL", server.api())],
        &[
            "release",
            "prune-previews",
            "--repo",
            "acme/widget",
            "--keep",
            "1",
        ],
    );
    assert!(prune.success, "stderr={}", prune.stderr);
    assert_eq!(prune.stdout, "nothing to prune\n");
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

fn run_redirect_status(
    work: &std::path::Path,
    path_env: &str,
    api: &PreviewServer,
) -> super::server::RunOutcome {
    run_ci(
        work,
        path_env,
        &[
            ("GITHUB_TOKEN", TOKEN),
            ("GITHUB_API_URL", api.api()),
            ("VELNOR_GH_VERSION", GH_VERSION),
            ("GH_HOST", "evil.example"),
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
    )
}

pub(super) fn run_redirected_version_asset_drops_authorization() {
    let api = PreviewServer::new(true);
    let storage = PreviewServer::new(false);
    let (_shim, path_env, log) = setup_mise_shim("asset-redirect");
    let work = fresh_dir("velnor-ci-preview-redir", "work");
    let version = format!("0.7.0-preview.3+{}", &COMMIT[..7]);
    storage.sticky(
        "GET",
        "/blob/VERSION",
        MockReply::raw(200, vec![], format!("{version}\n").into_bytes()),
    );
    let storage_url = format!("{}/blob/VERSION", storage.api());
    published_preview_routes(&api, MockReply::redirect(&storage_url));

    let run = run_redirect_status(work.path(), &path_env, &api);
    assert!(run.success, "stderr={}", run.stderr);
    let expected = format!("tag=preview-{COMMIT}\nstate=published\n");
    assert_eq!(run.stdout, expected);
    assert_eq!(run.github_output, expected);
    let storage_reqs = storage.requests();
    assert_eq!(storage_reqs.len(), 1);
    assert_eq!(storage_reqs[0].authorization, None);
    assert_eq!(
        storage_reqs[0].accept.as_deref(),
        Some("application/octet-stream")
    );
    assert_eq!(parse_shim_calls(&log)[0].gh_host, "unset");

    storage.push(
        "GET",
        "/blob/VERSION",
        MockReply::redirect("https://example.com/other"),
    );
    assert!(!run_redirect_status(work.path(), &path_env, &api).success);

    storage.push(
        "GET",
        "/blob/VERSION",
        MockReply::raw(404, vec![], b"missing".to_vec()),
    );
    assert!(!run_redirect_status(work.path(), &path_env, &api).success);
}

fn assert_attestation_call(call: &super::server::ShimCall) {
    assert_eq!(call.gh_token, TOKEN);
    assert_eq!(call.github_token, "unset");
    assert_eq!(call.gh_host, "unset");
    assert_eq!(call.gh_config_dir, "unset");
    assert_eq!(call.gh_enterprise_token, "unset");
    assert_eq!(call.mise_config, "unset");
    assert_eq!(
        &call.args[..9],
        [
            "--no-config",
            "--no-env",
            "--no-hooks",
            "exec",
            "gh@2.104.0",
            "--",
            "gh",
            "attestation",
            "verify",
        ]
    );
    assert!(call.args[9].ends_with("/VERSION"));
    assert_eq!(
        &call.args[10..],
        [
            "--repo",
            "acme/widget",
            "--signer-workflow",
            "acme/widget/.github/workflows/preview.yml",
            "--source-ref",
            "refs/heads/main",
            "--source-digest",
            COMMIT,
            "--signer-digest",
            COMMIT,
            "--deny-self-hosted-runners",
        ]
    );
}

fn run_attest_command(
    work: &std::path::Path,
    path_env: &str,
    api: &PreviewServer,
    args: &[&str],
) -> super::server::RunOutcome {
    run_ci(
        work,
        path_env,
        &[
            ("GITHUB_TOKEN", TOKEN),
            ("GITHUB_API_URL", api.api()),
            ("VELNOR_GH_VERSION", GH_VERSION),
            ("GH_HOST", "evil.example"),
            ("GH_CONFIG_DIR", "/tmp/evil"),
            ("GH_ENTERPRISE_TOKEN", "enterprise-secret"),
            ("MISE_CONFIG_FILE", "/tmp/evil.toml"),
        ],
        args,
    )
}

#[test]
fn gh_attestation_shim_verifies_args_and_redacts_token() {
    let api = PreviewServer::new(true);
    let version = format!("0.7.0-preview.3+{}", &COMMIT[..7]);
    published_preview_routes(
        &api,
        MockReply::raw(200, vec![], format!("{version}\n").into_bytes()),
    );
    let (_s1, path_status, log_status) = setup_mise_shim_with("attest-status", true, true);
    let work = fresh_dir("velnor-ci-preview-attest", "work");
    let status = run_attest_command(
        work.path(),
        &path_status,
        &api,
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
    assert!(!status.success);
    assert!(
        status.stderr.contains("attestation"),
        "stderr={}",
        status.stderr
    );
    assert!(!status.stderr.contains(TOKEN), "stderr={}", status.stderr);
    assert!(status.stderr.contains("***"), "stderr={}", status.stderr);
    assert_eq!(api.mutating_requests().len(), 0);

    let (_s2, path_tag, log_tag) = setup_mise_shim_with("attest-tag", true, false);
    let tag = run_attest_command(
        work.path(),
        &path_tag,
        &api,
        &[
            "release",
            "preview-tag",
            "--repo",
            "acme/widget",
            "--commit",
            COMMIT,
            "--version",
            &version,
            "--archive",
            "app.tar.gz",
        ],
    );
    assert!(!tag.success);
    assert_eq!(api.mutating_requests().len(), 0);

    let calls_status = parse_shim_calls(&log_status);
    let calls_tag = parse_shim_calls(&log_tag);
    assert_eq!(calls_status.len(), 1);
    assert_eq!(calls_tag.len(), 1);
    assert_attestation_call(&calls_status[0]);
    assert_attestation_call(&calls_tag[0]);
}
