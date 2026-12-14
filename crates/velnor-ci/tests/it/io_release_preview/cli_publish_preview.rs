// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};
use velnor_rust::sha256_hex;

use super::server::{COMMIT, MockReply, PreviewServer, TOKEN, run_ci};
use crate::support::fresh_dir;

fn preview_dist(work: &std::path::Path) -> (PathBuf, BTreeMap<&'static str, Vec<u8>>, Vec<Value>) {
    let dir = work.join("dist");
    fs::create_dir_all(&dir).unwrap_or_else(|e| unreachable!("{e}"));
    let payload: [(&str, &[u8]); 3] = [
        ("app-x86_64.tar.gz", b"preview-archive-payload"),
        ("COMMIT", COMMIT.as_bytes()),
        ("VERSION", b"0.7.0-preview.3+aaaaaaa\n"),
    ];
    let mut files = BTreeMap::new();
    let mut sums = String::new();
    for (name, bytes) in payload {
        fs::write(dir.join(name), bytes).unwrap_or_else(|e| unreachable!("{e}"));
        let _ = writeln!(sums, "{}  {name}", sha256_hex(bytes));
        files.insert(name, bytes.to_vec());
    }
    fs::write(dir.join("SHA256SUMS"), sums.as_bytes()).unwrap_or_else(|e| unreachable!("{e}"));
    files.insert("SHA256SUMS", sums.into_bytes());
    let uploaded = files
        .iter()
        .enumerate()
        .map(|(index, (name, bytes))| {
            json!({
                "id": u64::try_from(index).unwrap_or(0) + 10,
                "name": name,
                "state": "uploaded",
                "size": bytes.len(),
                "digest": format!("sha256:{}", sha256_hex(bytes)),
            })
        })
        .collect();
    (dir, files, uploaded)
}

fn mount_preview_draft(
    api: &PreviewServer,
    tag: &str,
    files: &BTreeMap<&'static str, Vec<u8>>,
    uploaded: Vec<Value>,
) {
    let upload_url = format!(
        "{}/repos/acme/widget/releases/99/assets{{?name,label}}",
        api.api()
    );
    api.sticky(
        "GET",
        "/repos/acme/widget/releases?per_page=100&page=1",
        MockReply::json(
            200,
            &json!([{
                "id": 99,
                "tag_name": tag,
                "draft": true,
                "prerelease": true,
                "author": {"login": "github-actions[bot]", "type": "Bot"},
                "upload_url": upload_url,
            }]),
        ),
    );
    api.push(
        "GET",
        "/repos/acme/widget/releases/99/assets?per_page=100&page=1",
        MockReply::json(200, &json!([])),
    );
    api.sticky(
        "GET",
        "/repos/acme/widget/releases/99/assets?per_page=100&page=1",
        MockReply::json(200, &Value::Array(uploaded)),
    );
    for name in files.keys() {
        api.sticky(
            "POST",
            &format!("/repos/acme/widget/releases/99/assets?name={name}"),
            MockReply::json(201, &json!({"id": 1, "name": name, "state": "uploaded"})),
        );
    }
    api.sticky(
        "PATCH",
        "/repos/acme/widget/releases/99",
        MockReply::json(
            200,
            &json!({
                "id": 99,
                "tag_name": tag,
                "draft": false,
                "upload_url": upload_url,
            }),
        ),
    );
}

#[test]
fn publish_preview_accepts_github_actions_and_uploads_comma_files() {
    let api = PreviewServer::new(true);
    let work = fresh_dir("velnor-ci-preview-publish", "work");
    let (dir, files, uploaded) = preview_dist(work.path());
    let tag = format!("preview-{COMMIT}");
    mount_preview_draft(&api, &tag, &files, uploaded);

    let dir_arg = dir.to_str().unwrap_or_else(|| unreachable!());
    let output = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[("GITHUB_TOKEN", TOKEN), ("GITHUB_API_URL", api.api())],
        &[
            "release",
            "publish",
            "--repo",
            "acme/widget",
            "--tag",
            &tag,
            "--app",
            "github-actions",
            "--dir",
            dir_arg,
            "app-x86_64.tar.gz,COMMIT,VERSION",
        ],
    );
    assert!(output.success, "stderr={}", output.stderr);
    for name in ["app-x86_64.tar.gz", "COMMIT", "VERSION", "SHA256SUMS"] {
        assert!(
            output.stdout.contains(&format!("uploaded {name}")),
            "{}",
            output.stdout
        );
    }
    assert!(
        output.stdout.contains("published release preview-"),
        "{}",
        output.stdout
    );

    let requests = api.mutating_requests();
    for (name, expected_bytes) in &files {
        let target = format!("/repos/acme/widget/releases/99/assets?name={name}");
        let upload = requests
            .iter()
            .find(|req| req.method == "POST" && req.target == target);
        assert_eq!(
            upload.map(|req| req.body.as_bytes()),
            Some(expected_bytes.as_slice()),
            "uploaded body mismatch for {name}"
        );
    }
    assert!(requests.iter().any(|req| {
        req.method == "PATCH"
            && req.target == "/repos/acme/widget/releases/99"
            && req.body == r#"{"draft":false}"#
    }));
}

#[test]
fn publish_refuses_shared_bot_app_for_non_preview_tags_before_token_or_http() {
    let api = PreviewServer::new(true);
    let work = fresh_dir("velnor-ci-preview-publish-refuse", "work");
    let full_preview = format!("preview-{COMMIT}");
    for (tag, app, expected_code) in [
        ("v1.2.3", "github-actions", 1),
        ("preview-abc", "github-actions", 1),
        (full_preview.as_str(), "dependabot", 2),
    ] {
        let result = run_ci(
            work.path(),
            "/usr/bin:/bin",
            &[("GITHUB_API_URL", api.api())],
            &[
                "release",
                "publish",
                "--repo",
                "acme/widget",
                "--tag",
                tag,
                "--app",
                app,
                "a.tar.gz",
            ],
        );
        assert_eq!(
            result.code,
            Some(expected_code),
            "{tag}/{app}: stderr={}",
            result.stderr
        );
        assert!(
            result.stderr.contains("shared bot"),
            "{tag}/{app}: stderr={}",
            result.stderr
        );
    }
    assert!(api.requests().is_empty());
}
