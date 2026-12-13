// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod errors;
mod server;
mod unit;

use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::{Value, json};

use self::server::{
    MockServer, Reply, TAP, TOKEN, WORKFLOW, base_command, holding_listener, run_dispatch,
    trap_listener,
};
use crate::support::output_within;

fn default_args<'a>() -> [&'a str; 6] {
    ["--tap", TAP, "--formula", "widget", "--tag", "v1.2.3"]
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
        let summary: Vec<(&str, &str)> = requests
            .iter()
            .map(|r| (r.method.as_str(), r.path.as_str()))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("GET", format!("/repos/{TAP}").as_str()),
                (
                    "GET",
                    format!("/repos/{TAP}/actions/workflows/{WORKFLOW}").as_str()
                ),
                (
                    "POST",
                    format!("/repos/{TAP}/actions/workflows/{WORKFLOW}/dispatches").as_str()
                ),
            ]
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
    let summary: Vec<(&str, &str)> = requests
        .iter()
        .map(|r| (r.method.as_str(), r.path.as_str()))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("GET", format!("/repos/{TAP}").as_str()),
            (
                "GET",
                format!("/repos/{TAP}/actions/workflows/{WORKFLOW}").as_str()
            ),
            (
                "PUT",
                format!("/repos/{TAP}/actions/workflows/{WORKFLOW}/enable").as_str()
            ),
            (
                "POST",
                format!("/repos/{TAP}/actions/workflows/{WORKFLOW}/dispatches").as_str()
            ),
        ]
    );
    assert!(requests[2].body.is_empty(), "enable PUT must be bodiless");
}

#[test]
fn a_manually_disabled_workflow_is_left_disabled() {
    for (state, expect_visible, expect_mask) in [
        ("disabled_manually", Some("disabled_manually"), false),
        ("disabled_other", Some("disabled_other"), false),
        (TOKEN, None, true),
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
            assert!(stderr.contains("***"), "stderr: {stderr}");
        }
        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|r| r.method == "GET"));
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
        state.dispatch_reply = Some(Reply::redirect(&format!("{target_url}/dispatches")));
    });
    let output = run_dispatch(&server.api, &default_args(), &[], &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(output.stdout, b"");
    assert_eq!(target_hits.load(Ordering::SeqCst), 0);
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[2].method, "POST");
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
    let output = output_within(&mut command, Duration::from_secs(30))
        .unwrap_or_else(|| unreachable!("dispatch exceeded the 30-second watchdog"));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(output.stdout, b"");
    let stderr = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
    assert!(stderr.contains("time"), "stderr: {stderr}");
    assert_eq!(accepts.load(Ordering::SeqCst), 1);
}
