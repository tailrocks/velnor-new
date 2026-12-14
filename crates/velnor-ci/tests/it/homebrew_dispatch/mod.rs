// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod cask;
mod errors;
mod server;

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use self::server::{
    MockServer, RecordedRequest, Reply, TAP, TOKEN, WORKFLOW, base_command, holding_listener,
    run_dispatch, trap_listener,
};
use crate::support::output_within;

fn default_args<'a>() -> [&'a str; 6] {
    ["--tap", TAP, "--formula", "widget", "--tag", "v1.2.3"]
}

fn assert_initial_gets(requests: &[RecordedRequest]) {
    let repo_path = format!("/repos/{TAP}");
    let workflow_path = format!("/repos/{TAP}/actions/workflows/{WORKFLOW}");
    let first_two: BTreeSet<(&str, &str)> = requests[..2]
        .iter()
        .map(|r| (r.method.as_str(), r.path.as_str()))
        .collect();
    assert_eq!(
        first_two,
        BTreeSet::from([("GET", repo_path.as_str()), ("GET", workflow_path.as_str())])
    );
}

#[test]
fn active_workflow_dispatches_stable_and_preview_and_custom_origin() {
    let preview_tag = format!("preview-{}", "a".repeat(40));
    let cases = [
        (
            "widget",
            "v1.2.3",
            None,
            format!("https://github.com/{TAP}/actions/runs/987654"),
        ),
        (
            "widget-preview",
            preview_tag.as_str(),
            None,
            format!("https://github.com/{TAP}/actions/runs/987654"),
        ),
        (
            "widget",
            "v1.2.3",
            Some("https://ghe.example.com"),
            "https://ghe.example.com/Acme/Homebrew-Tools/actions/runs/987654".to_owned(),
        ),
    ];
    for (formula, tag, server_url, html_url) in cases {
        let server = MockServer::start();
        let expected_html = html_url.clone();
        server.with_state(|state| {
            state.dispatch_reply = Some(Reply::json(
                200,
                json!({
                    "workflow_run_id": 987_654,
                    "run_url": format!("https://api.github.com/repos/{TAP}/actions/runs/987654"),
                    "html_url": expected_html,
                })
                .to_string(),
            ));
        });
        let env: Vec<(&str, &str)> = server_url
            .iter()
            .map(|url| ("GITHUB_SERVER_URL", *url))
            .collect();
        let output = run_dispatch(
            &server.api,
            &["--tap", TAP, "--formula", formula, "--tag", tag],
            &env,
            &[],
        );
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("dispatched {formula} {tag} to {TAP}: run 987654 {html_url}\n")
        );
        let requests = server.requests();
        assert_eq!(requests.len(), 3);
        assert_initial_gets(&requests);
        assert_eq!(
            (requests[2].method.as_str(), requests[2].path.as_str()),
            (
                "POST",
                format!("/repos/{TAP}/actions/workflows/{WORKFLOW}/dispatches").as_str()
            )
        );
        for req in &requests {
            assert_eq!(
                req.authorization.as_deref(),
                Some(format!("Bearer {TOKEN}").as_str())
            );
            assert_eq!(req.api_version.as_deref(), Some("2022-11-28"));
            assert!(!req.path.contains(TOKEN));
            assert!(!req.body.contains(TOKEN));
            let non_auth: String = req
                .raw_headers
                .lines()
                .filter(|line| !line.to_ascii_lowercase().starts_with("authorization:"))
                .collect();
            assert!(!non_auth.contains(TOKEN));
        }
        let body: Value =
            serde_json::from_str(&requests[2].body).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(
            body,
            json!({
                "ref": "release/default",
                "inputs": { "formula": formula, "tag": tag },
                "return_run_details": true
            })
        );
    }
}

#[test]
fn enable_comes_before_dispatch() {
    let server = MockServer::start();
    server.with_state(|state| {
        state.workflow_state = "disabled_inactivity".to_owned();
    });
    let output = run_dispatch(&server.api, &default_args(), &[], &[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!(
            "dispatched widget v1.2.3 to {TAP}: run 987654 https://github.com/{TAP}/actions/runs/987654\n"
        )
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 4);
    assert_initial_gets(&requests);
    assert_eq!(
        (requests[2].method.as_str(), requests[2].path.as_str()),
        (
            "PUT",
            format!("/repos/{TAP}/actions/workflows/{WORKFLOW}/enable").as_str()
        )
    );
    assert!(requests[2].body.is_empty(), "enable PUT must be bodiless");
    assert_eq!(
        (requests[3].method.as_str(), requests[3].path.as_str()),
        (
            "POST",
            format!("/repos/{TAP}/actions/workflows/{WORKFLOW}/dispatches").as_str()
        )
    );
}

#[test]
fn a_manually_disabled_workflow_is_left_disabled() {
    let split_token = format!("{}\u{0007}{}", &TOKEN[..10], &TOKEN[10..]);
    for (state, expect_visible, expect_mask) in [
        ("disabled_manually", Some("disabled_manually"), false),
        ("disabled_other", Some("disabled_other"), false),
        (TOKEN, None, true),
        (split_token.as_str(), None, true),
    ] {
        let server = MockServer::start();
        server.with_state(|st| {
            st.workflow_state = state.to_owned();
        });
        let output = run_dispatch(&server.api, &default_args(), &[], &[]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(output.stdout, b"");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains(TOKEN), "token leaked: {stderr}");
        if let Some(name) = expect_visible {
            assert!(stderr.contains(name), "stderr: {stderr}");
        }
        if expect_mask {
            assert!(!stderr.contains(&TOKEN[..10]), "prefix leaked: {stderr}");
            assert!(!stderr.contains(&TOKEN[10..]), "suffix leaked: {stderr}");
            assert!(stderr.contains("***"), "stderr: {stderr}");
        }
        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        assert_initial_gets(&requests);
    }
}

#[test]
fn a_failed_enable_stops_before_the_dispatch() {
    for status in [403, 500, 200] {
        let server = MockServer::start();
        server.with_state(|state| {
            state.workflow_state = "disabled_inactivity".to_owned();
            state.enable_reply = Some(Reply::json(status, r#"{"message":"blocked"}"#));
        });
        let output = run_dispatch(&server.api, &default_args(), &[], &[]);
        assert_eq!(output.status.code(), Some(1), "{status}: {output:?}");
        assert_eq!(output.stdout, b"");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let expected = format!("could not enable {WORKFLOW} in {TAP}: HTTP {status}");
        assert!(stderr.contains(&expected), "stderr: {stderr}");
        let requests = server.requests();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[2].method, "PUT");
    }

    let (target_url, target_hits) = trap_listener(Reply::json(200, "{}"));
    let server = MockServer::start();
    server.with_state(|state| {
        state.workflow_state = "disabled_inactivity".to_owned();
        state.enable_reply = Some(Reply::redirect(&format!("{target_url}/enable")));
    });
    let output = run_dispatch(&server.api, &default_args(), &[], &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(output.stdout, b"");
    assert_eq!(target_hits.load(Ordering::SeqCst), 0);
    assert_eq!(server.requests().len(), 3);
}

#[test]
fn a_redirected_dispatch_is_not_followed() {
    for status in [302_u16, 307] {
        let (target_url, target_hits) = trap_listener(Reply::json(
            200,
            json!({
                "workflow_run_id": 987_654,
                "run_url": format!("https://api.github.com/repos/{TAP}/actions/runs/987654"),
                "html_url": format!("https://github.com/{TAP}/actions/runs/987654"),
            })
            .to_string(),
        ));
        let server = MockServer::start();
        server.with_state(|state| {
            state.dispatch_reply = Some(Reply::redirect_status(
                status,
                &format!("{target_url}/dispatches"),
            ));
        });
        let output = run_dispatch(&server.api, &default_args(), &[], &[]);
        assert_eq!(output.status.code(), Some(1), "POST {status}: {output:?}");
        assert_eq!(output.stdout, b"");
        assert_eq!(target_hits.load(Ordering::SeqCst), 0);
        let requests = server.requests();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[2].method, "POST");
    }

    for (is_repo, target_body) in [
        (true, r#"{"id":1,"default_branch":"main"}"#),
        (false, r#"{"id":2,"state":"active"}"#),
    ] {
        let (target_url, target_hits) = trap_listener(Reply::json(200, target_body));
        let server = MockServer::start();
        server.with_state(|state| {
            let reply = Reply::redirect(&format!("{target_url}/redirected"));
            if is_repo {
                state.repo_reply = Some(reply);
            } else {
                state.workflow_reply = Some(reply);
            }
        });
        let output = run_dispatch(&server.api, &default_args(), &[], &[]);
        assert_eq!(output.status.code(), Some(1), "GET 302: {output:?}");
        assert_eq!(output.stdout, b"");
        assert_eq!(target_hits.load(Ordering::SeqCst), 0);
        let requests = server.requests();
        assert!((1..=2).contains(&requests.len()));
        assert!(requests.iter().all(|r| r.method == "GET"));
    }
}

#[test]
fn loopback_dispatch_bypasses_the_proxy() {
    let (proxy_url, proxy_hits) = trap_listener(Reply::json(502, "{}"));
    let server = MockServer::start();
    let upper_api = server.api.replacen("http://", "HTTP://", 1);
    for api in [server.api.as_str(), upper_api.as_str()] {
        let output = run_dispatch(
            api,
            &default_args(),
            &[
                ("ALL_PROXY", &proxy_url),
                ("HTTP_PROXY", &proxy_url),
                ("HTTPS_PROXY", &proxy_url),
            ],
            &[],
        );
        assert_eq!(output.status.code(), Some(0), "{api}: {output:?}");
    }
    assert_eq!(proxy_hits.load(Ordering::SeqCst), 0);
    assert_eq!(server.requests().len(), 6);
}

#[test]
fn dispatch_times_out_without_retry() {
    let (api, accepts, _held) = holding_listener();
    let mut command = base_command(
        &api,
        &[
            "homebrew",
            "dispatch",
            "--tap",
            TAP,
            "--formula",
            "widget",
            "--tag",
            "v1.2.3",
        ],
    );
    let started = Instant::now();
    let output = output_within(&mut command, Duration::from_secs(30))
        .unwrap_or_else(|| unreachable!("dispatch exceeded the 30-second watchdog"));
    let elapsed = started.elapsed();
    assert!(elapsed >= Duration::from_secs(14), "elapsed: {elapsed:?}");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(output.stdout, b"");
    let stderr = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
    assert!(stderr.contains("time"), "stderr: {stderr}");
    assert_eq!(accepts.load(Ordering::SeqCst), 1);
}
