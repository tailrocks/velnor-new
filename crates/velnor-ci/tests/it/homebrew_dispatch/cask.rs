// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use super::server::{MockServer, TAP, WORKFLOW, run_dispatch};

#[test]
fn dispatches_cask_payload_with_scrubbed_environment() {
    let server = MockServer::start();
    let args = ["--tap", TAP, "--cask", "widget-app", "--tag", "v1.2.3"];
    let out = run_dispatch(
        &server.api,
        &args,
        &[
            ("LEAKY_SECRET", "topsecret"),
            ("HTTP_PROXY", "http://127.0.0.1:9"),
        ],
        &[],
    );
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.starts_with(&format!(
            "dispatched widget-app v1.2.3 to {TAP}: run 987654 "
        )),
        "{stdout}"
    );
    let requests = server.requests();
    let dispatch_req = requests
        .iter()
        .find(|req| {
            req.method == "POST"
                && req.path == format!("/repos/{TAP}/actions/workflows/{WORKFLOW}/dispatches")
        })
        .unwrap_or_else(|| unreachable!("dispatch POST request"));
    let body: Value =
        serde_json::from_str(&dispatch_req.body).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        body["inputs"],
        json!({
            "cask": "widget-app",
            "tag": "v1.2.3",
        })
    );
    assert!(body["inputs"].get("formula").is_none());
}

#[test]
fn refuses_missing_or_conflicting_formula_and_cask_flags() {
    let server = MockServer::start();
    let both = [
        "--tap",
        TAP,
        "--formula",
        "widget",
        "--cask",
        "widget-app",
        "--tag",
        "v1.2.3",
    ];
    let both_out = run_dispatch(&server.api, &both, &[], &[]);
    assert_eq!(both_out.status.code(), Some(2));
    assert_eq!(server.requests().len(), 0);

    let neither = ["--tap", TAP, "--tag", "v1.2.3"];
    let neither_out = run_dispatch(&server.api, &neither, &[], &[]);
    assert_eq!(neither_out.status.code(), Some(2));
    assert_eq!(server.requests().len(), 0);
}
