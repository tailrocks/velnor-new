// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use super::default_args;
use super::server::{MockServer, Reply, TAP, TOKEN, WORKFLOW, run_dispatch};

fn run_json_reply(run_id: &serde_json::Value, html_url: impl Into<String>) -> String {
    json!({
        "workflow_run_id": run_id,
        "run_url": format!("https://api.github.com/repos/{TAP}/actions/runs/1"),
        "html_url": html_url.into(),
    })
    .to_string()
}

#[test]
fn failed_first_get_sends_no_further_request() {
    let server = MockServer::start();
    server.with_state(|state| {
        state.repo_reply = Some(Reply::json(500, r#"{"message":"boom"}"#));
    });
    let output = run_dispatch(&server.api, &default_args(), &[], &[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn non_200_get_responses_stop_without_subsequent_requests() {
    let first_201 = MockServer::start();
    first_201.with_state(|state| {
        state.repo_reply = Some(Reply::json(201, r#"{"id":1,"default_branch":"main"}"#));
    });
    let out1 = run_dispatch(&first_201.api, &default_args(), &[], &[]);
    assert_eq!(out1.status.code(), Some(1));
    assert_eq!(out1.stdout, b"");
    assert_eq!(first_201.requests().len(), 1);

    let second_201 = MockServer::start();
    second_201.with_state(|state| {
        state.workflow_reply = Some(Reply::json(201, r#"{"state":"active"}"#));
    });
    let out2 = run_dispatch(&second_201.api, &default_args(), &[], &[]);
    assert_eq!(out2.status.code(), Some(1));
    assert_eq!(out2.stdout, b"");
    assert_eq!(second_201.requests().len(), 2);
}

#[test]
fn missing_404_and_410_on_every_request_report_not_found() {
    let expected = format!(
        "the tap {TAP}, or its workflow {WORKFLOW}, was not found, or the token cannot see it; check that the dispatch App is installed on the tap"
    );
    for status in [404_u16, 410] {
        for step in 0..4 {
            let server = MockServer::start();
            server.with_state(|state| {
                state.workflow_state = "disabled_inactivity".to_owned();
                let reply = Reply::json(status, r#"{"message":"missing"}"#);
                match step {
                    0 => state.repo_reply = Some(reply),
                    1 => state.workflow_reply = Some(reply),
                    2 => state.enable_reply = Some(reply),
                    _ => state.dispatch_reply = Some(reply),
                }
            });
            let output = run_dispatch(&server.api, &default_args(), &[], &[]);
            assert_eq!(output.status.code(), Some(1), "status={status} step={step}");
            assert_eq!(output.stdout, b"");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.contains(&expected),
                "status={status} step={step}: {stderr}"
            );
            assert_eq!(server.requests().len(), step + 1);
        }
    }
}

#[test]
fn post_204_and_201_fail_with_empty_stdout_and_no_retry() {
    let server_204 = MockServer::start();
    server_204.with_state(|state| {
        state.dispatch_reply = Some(Reply {
            status: 204,
            headers: Vec::new(),
            body: String::new(),
        });
    });
    let out_204 = run_dispatch(&server_204.api, &default_args(), &[], &[]);
    assert_eq!(out_204.status.code(), Some(1));
    assert_eq!(out_204.stdout, b"");
    assert!(
        String::from_utf8_lossy(&out_204.stderr)
            .contains("GitHub returned no run details; the workflow may already have started")
    );
    assert_eq!(server_204.requests().len(), 3);

    let server_201 = MockServer::start();
    server_201.with_state(|state| {
        state.dispatch_reply = Some(Reply::json(
            201,
            run_json_reply(
                &json!(1),
                format!("https://github.com/{TAP}/actions/runs/1"),
            ),
        ));
    });
    let out_201 = run_dispatch(&server_201.api, &default_args(), &[], &[]);
    assert_eq!(out_201.status.code(), Some(1));
    assert_eq!(out_201.stdout, b"");
    assert_eq!(server_201.requests().len(), 3);
}

#[test]
fn api_422_body_and_headers_scrub_token_across_boundaries() {
    let pad = "a".repeat(492);
    let server = MockServer::start();
    server.with_state(|state| {
        state.dispatch_reply = Some(Reply {
            status: 422,
            headers: vec![
                ("content-type".to_owned(), "application/json".to_owned()),
                ("retry-after".to_owned(), format!("wait-{TOKEN}")),
                ("x-ratelimit-remaining".to_owned(), format!("{pad}{TOKEN}")),
            ],
            body: json!({
                "message": format!("bad {pad}{TOKEN} detail"),
                "documentation_url": format!("https://docs.github.com/{TOKEN}")
            })
            .to_string(),
        });
    });
    let output = run_dispatch(&server.api, &default_args(), &[], &[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("http status: 422"), "{stderr}");
    assert!(stderr.contains("bad "), "{stderr}");
    assert!(stderr.contains("retry-after: wait-***"), "{stderr}");
    assert!(!stderr.contains(TOKEN), "token leaked: {stderr}");
    assert!(!stderr.contains(&TOKEN[..10]), "prefix leaked: {stderr}");

    let big_server = MockServer::start();
    let big_pad = "b".repeat(65_530);
    big_server.with_state(|state| {
        state.dispatch_reply = Some(Reply {
            status: 422,
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            body: json!({ "ignored": big_pad, "message": TOKEN }).to_string(),
        });
    });
    let big_out = run_dispatch(&big_server.api, &default_args(), &[], &[]);
    assert_eq!(big_out.status.code(), Some(1));
    assert_eq!(big_out.stdout, b"");
    let big_err = String::from_utf8_lossy(&big_out.stderr);
    assert!(big_err.contains("http status: 422"), "{big_err}");
    assert!(!big_err.contains(TOKEN), "{big_err}");
    assert!(!big_err.contains(&TOKEN[..10]), "{big_err}");
}

#[test]
fn unsafe_dispatch_responses_fail_closed() {
    let numeric_token = "44556677";
    let bad_authorities = [
        "evil.example",
        "user@github.com",
        "github.com:notaport",
        "github.com:99999",
        "github.com:+443",
        "github.com:0",
        "github.com:0443",
        "github.com:",
        "github.com:8443",
    ];
    let bad_suffixes = ["\n::error::forged", &format!("/{TOKEN}"), "?x=1", "#frag"];
    let mut bad_bodies: Vec<(&str, String)> = bad_authorities
        .into_iter()
        .map(|auth| {
            (
                TOKEN,
                run_json_reply(&json!(1), format!("https://{auth}/{TAP}/actions/runs/1")),
            )
        })
        .chain(bad_suffixes.into_iter().map(|tail| {
            let url = format!("https://github.com/{TAP}/actions/runs/1{tail}");
            (TOKEN, run_json_reply(&json!(1), url))
        }))
        .collect();
    let other = "https://github.com/other/homebrew-tools/actions/runs/1";
    let ok_url = format!("https://github.com/{TAP}/actions/runs/1");
    bad_bodies.extend([
        (TOKEN, run_json_reply(&json!(1), other)),
        (TOKEN, run_json_reply(&json!(TOKEN), &ok_url)),
        (
            numeric_token,
            run_json_reply(
                &json!(44_556_677),
                format!("https://github.com/{TAP}/actions/runs/44556677"),
            ),
        ),
        (
            TOKEN,
            run_json_reply(
                &json!(0),
                format!("https://github.com/{TAP}/actions/runs/0"),
            ),
        ),
    ]);
    assert_bad_bodies(&bad_bodies);
}

fn assert_bad_bodies(cases: &[(&str, String)]) {
    for (tok, body) in cases {
        let server = MockServer::start();
        server.with_state(|state| {
            state.dispatch_reply = Some(Reply::json(200, body.clone()));
        });
        let out = run_dispatch(&server.api, &default_args(), &[("GITHUB_TOKEN", tok)], &[]);
        assert_eq!(out.status.code(), Some(1), "{body}");
        assert_eq!(out.stdout, b"");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!stderr.contains(tok), "{stderr}");
        assert!(!stderr.contains("::error::forged"), "{stderr}");
    }
}

#[test]
fn malformed_dispatch_and_workflow_json_give_endpoint_diagnostics() {
    let repo_bad = MockServer::start();
    repo_bad.with_state(|state| {
        state.repo_reply = Some(Reply::json(200, "{not json"));
    });
    let repo_out = run_dispatch(&repo_bad.api, &default_args(), &[], &[]);
    assert_eq!(repo_out.status.code(), Some(1));
    assert_eq!(repo_out.stdout, b"");
    assert!(String::from_utf8_lossy(&repo_out.stderr).contains(&format!(
        "GET /repos/{TAP} returned malformed repository JSON"
    )));

    let wf_bad = MockServer::start();
    wf_bad.with_state(|state| {
        state.workflow_reply = Some(Reply::json(200, format!("{{\"state\": {TOKEN}")));
    });
    let wf_out = run_dispatch(&wf_bad.api, &default_args(), &[], &[]);
    assert_eq!(wf_out.status.code(), Some(1));
    assert_eq!(wf_out.stdout, b"");
    let wf_err = String::from_utf8_lossy(&wf_out.stderr);
    assert!(
        wf_err.contains(&format!(
            "GET /repos/{TAP}/actions/workflows/{WORKFLOW} returned malformed workflow JSON"
        )),
        "{wf_err}"
    );
    assert!(!wf_err.contains(TOKEN));

    let post_bad = MockServer::start();
    post_bad.with_state(|state| {
        state.dispatch_reply = Some(Reply::json(200, "{not json"));
    });
    let post_out = run_dispatch(&post_bad.api, &default_args(), &[], &[]);
    assert_eq!(post_out.status.code(), Some(1));
    assert_eq!(post_out.stdout, b"");
    let post_err = String::from_utf8_lossy(&post_out.stderr);
    assert!(
        post_err.contains(&format!(
            "POST /repos/{TAP}/actions/workflows/{WORKFLOW}/dispatches returned malformed dispatch JSON"
        )),
        "{post_err}"
    );
}

#[test]
fn invalid_environment_and_cli_arguments_make_zero_requests() {
    let server = MockServer::start();
    assert_bad_api_and_token(&server);
    assert_bad_server_urls(&server);
    assert_bad_cli_args(&server);
    assert_eq!(server.requests().len(), 0);
}

fn assert_bad_api_and_token(server: &MockServer) {
    let alt_loopback = server.api.replace("127.0.0.1", "127.0.0.2");
    for bad_api in [
        "http://example.com",
        alt_loopback.as_str(),
        "",
        "http://[::1",
        "not a url",
    ] {
        let out = run_dispatch(bad_api, &default_args(), &[], &[]);
        assert_eq!(out.status.code(), Some(1), "{bad_api}");
        assert_eq!(out.stdout, b"");
        assert!(
            String::from_utf8_lossy(&out.stderr)
                .contains("GITHUB_API_URL must use HTTPS or loopback HTTP"),
            "{bad_api}"
        );
    }
    for (overrides, removals) in [
        (vec![], vec!["GITHUB_TOKEN"]),
        (vec![("GITHUB_TOKEN", "")], vec![]),
    ] {
        let out = run_dispatch(&server.api, &default_args(), &overrides, &removals);
        assert_eq!(out.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("set GITHUB_TOKEN to a GitHub token")
        );
    }
}

fn assert_bad_server_urls(server: &MockServer) {
    for bad_server in [
        "http://github.com",
        "https://user@github.com",
        "https://github.com/sub",
        "https://github.com//",
        "https://github.com?x=1",
        "https://github.com#frag",
        "https://github.com ",
        "https://github.com:notaport",
        "https://github.com:99999",
        "https://github.com:+443",
        "https://github.com:0",
        "https://github.com:0443",
        "https://github.com:",
        "https://[::1]:bad",
    ] {
        let out = run_dispatch(
            &server.api,
            &default_args(),
            &[("GITHUB_SERVER_URL", bad_server)],
            &[],
        );
        assert_eq!(out.status.code(), Some(1), "{bad_server}");
        assert_eq!(out.stdout, b"");
    }
}

fn assert_bad_cli_args(server: &MockServer) {
    let cli_cases = [
        (
            [
                "--tap",
                "acme/tools",
                "--formula",
                "widget",
                "--tag",
                "v1.2.3",
            ],
            "tap must be owner/homebrew-name with a homebrew- repository prefix",
        ),
        (
            ["--tap", TAP, "--formula", "Bad_Name", "--tag", "v1.2.3"],
            "must match [a-z][a-z0-9]*(-[a-z0-9]+)* and be at most 64 characters",
        ),
        (
            ["--tap", TAP, "--formula", "widget", "--tag", "v1 2"],
            "tag `v1 2`",
        ),
        (
            ["--tap", TAP, "--formula", "widget", "--tag", "v1..2"],
            "is not a valid Git tag ref",
        ),
        (
            ["--tap", TAP, "--formula", "widget", "--tag", "v1.2.lock"],
            "is not a valid Git tag ref",
        ),
    ];
    for (args, expected) in cli_cases {
        let out = run_dispatch(&server.api, &args, &[], &[]);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(expected), "{args:?}: {stderr}");
    }
}
