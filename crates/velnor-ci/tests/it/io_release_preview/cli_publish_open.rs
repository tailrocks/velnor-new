// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::PathBuf;

use serde_json::json;
use velnor_rust::sha256_hex;

use super::server::{
    COMMIT, GH_VERSION, HEAD_OTHER, MockReply, PreviewServer, TOKEN, release_json, run_ci,
};
use crate::support::fresh_dir;

fn setup_open_routes(api: &PreviewServer, tag: &str) {
    api.sticky(
        "GET",
        "/repos/acme/widget/releases?per_page=100&page=1",
        MockReply::json(200, &json!([])),
    );
    api.sticky(
        "GET",
        "/repos/acme/widget",
        MockReply::json(200, &json!({"id": 1, "default_branch": "main"})),
    );
    api.sticky(
        "GET",
        "/repos/acme/widget/branches/main",
        MockReply::json(200, &json!({"name": "main", "commit": {"sha": COMMIT}})),
    );
    api.sticky(
        "GET",
        &format!("/repos/acme/widget/git/matching-refs/tags/{tag}"),
        MockReply::json(200, &json!([])),
    );
    api.sticky(
        "POST",
        "/repos/acme/widget/git/refs",
        MockReply::json(201, &json!({"ref": format!("refs/tags/{tag}")})),
    );
    api.sticky(
        "GET",
        &format!("/repos/acme/widget/git/ref/tags/{tag}"),
        MockReply::json(200, &json!({"object": {"type": "commit", "sha": COMMIT}})),
    );
    api.sticky(
        "POST",
        "/repos/acme/widget/releases",
        MockReply::json(201, &json!({"id": 77})),
    );
}

#[test]
fn open_and_superseded_outputs() {
    let api = PreviewServer::new(true);
    let work = fresh_dir("velnor-ci-preview-open", "work");
    let tag = format!("preview-{COMMIT}");
    let version = format!("0.7.0-preview.3+{}", &COMMIT[..7]);
    setup_open_routes(&api, &tag);
    let listing = "/repos/acme/widget/releases?per_page=100&page=1";
    api.push("GET", listing, MockReply::json(200, &json!([])));
    api.sticky(
        "GET",
        listing,
        MockReply::json(
            200,
            &json!([release_json(
                77,
                &tag,
                &version,
                true,
                true,
                "2026-01-03T00:00:00Z",
                None,
                ("github-actions[bot]", "Bot"),
            )]),
        ),
    );

    let opened = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[
            ("GITHUB_TOKEN", TOKEN),
            ("GITHUB_API_URL", api.api()),
            ("VELNOR_GH_VERSION", GH_VERSION),
        ],
        &[
            "release",
            "preview-tag",
            "--repo",
            "acme/widget",
            "--commit",
            COMMIT,
            "--version",
            &version,
            "--archive=a.tar.gz,b.tar.gz",
        ],
    );
    assert!(opened.success, "stderr={}", opened.stderr);
    assert_eq!(opened.stdout, format!("tag={tag}\nstate=open\n"));
    assert_eq!(opened.github_output, opened.stdout);
    assert_eq!(opened.stderr, "");
    assert!(api.mutating_requests().iter().any(|req| {
        req.method == "POST"
            && req.target == "/repos/acme/widget/releases"
            && req.body.contains("\"prerelease\":true")
    }));
    let requests = api.requests();
    let created = requests
        .iter()
        .position(|req| req.method == "POST" && req.target == "/repos/acme/widget/releases")
        .unwrap_or_else(|| unreachable!("the draft is created"));
    assert!(
        requests[created..]
            .iter()
            .any(|req| req.method == "GET" && req.target == listing)
    );

    api.push(
        "GET",
        "/repos/acme/widget/branches/main",
        MockReply::json(200, &json!({"name": "main", "commit": {"sha": HEAD_OTHER}})),
    );
    let superseded = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[
            ("GITHUB_TOKEN", TOKEN),
            ("GITHUB_API_URL", api.api()),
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
            "a.tar.gz",
            "--archive",
            "b.tar.gz",
        ],
    );
    assert!(superseded.success);
    assert_eq!(superseded.stdout, format!("tag={tag}\nstate=superseded\n"));
    assert_eq!(superseded.github_output, superseded.stdout);
    assert!(
        superseded
            .stderr
            .contains(&format!("skip preview {COMMIT}:"))
    );
}

#[test]
fn metadata_redirect_and_title_mismatch_fail() {
    let api = PreviewServer::new(true);
    let work = fresh_dir("velnor-ci-preview-badmeta", "work");
    let tag = format!("preview-{COMMIT}");
    setup_open_routes(&api, &tag);

    api.push(
        "GET",
        "/repos/acme/widget",
        MockReply::redirect("https://example.com/other"),
    );
    let redir_meta = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[
            ("GITHUB_TOKEN", TOKEN),
            ("GITHUB_API_URL", api.api()),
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
            "a.tar.gz",
        ],
    );
    assert!(!redir_meta.success);

    api.push(
        "GET",
        "/repos/acme/widget/releases?per_page=100&page=1",
        MockReply::json(
            200,
            &json!([release_json(
                88,
                &tag,
                "0.7.0-preview.1+1234567",
                false,
                true,
                "2026-01-03T00:00:00Z",
                Some("2026-01-03T00:00:00Z"),
                ("github-actions[bot]", "Bot"),
            )]),
        ),
    );
    let bad_title = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[
            ("GITHUB_TOKEN", TOKEN),
            ("GITHUB_API_URL", api.api()),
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
            "a.tar.gz",
        ],
    );
    assert!(!bad_title.success);
}

fn setup_publish_dir_and_server(work: &std::path::Path, api: &PreviewServer) -> PathBuf {
    let dir = work.join("dist");
    fs::create_dir_all(&dir).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(dir.join("a.tar.gz"), b"").unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(dir.join("b.tar.gz"), b"").unwrap_or_else(|e| unreachable!("{e}"));
    let empty_sha = sha256_hex(b"");
    let sums = format!("{empty_sha}  a.tar.gz\n{empty_sha}  b.tar.gz\n");
    fs::write(dir.join("SHA256SUMS"), &sums).unwrap_or_else(|e| unreachable!("{e}"));
    let sums_sha = sha256_hex(sums.as_bytes());
    api.sticky(
        "GET",
        "/repos/acme/widget/releases?per_page=100&page=1",
        MockReply::json(
            200,
            &json!([{
                "id": 99,
                "tag_name": "v0.7.0",
                "draft": true,
                "author": {"login": "acme-bot[bot]", "type": "Bot"},
                "upload_url": format!("{}/repos/acme/widget/releases/99/assets{{?name,label}}", api.api()),
            }]),
        ),
    );
    api.sticky(
        "GET",
        "/repos/acme/widget/releases/99/assets?per_page=100&page=1",
        MockReply::json(
            200,
            &json!([
                {"id": 1, "name": "a.tar.gz", "state": "uploaded", "size": 0, "digest": format!("sha256:{empty_sha}")},
                {"id": 2, "name": "b.tar.gz", "state": "uploaded", "size": 0, "digest": format!("sha256:{empty_sha}")},
                {"id": 3, "name": "SHA256SUMS", "state": "uploaded", "size": sums.len(), "digest": format!("sha256:{sums_sha}")},
            ]),
        ),
    );
    api.sticky(
        "PATCH",
        "/repos/acme/widget/releases/99",
        MockReply::json(
            200,
            &json!({
                "id": 99,
                "tag_name": "v0.7.0",
                "draft": false,
                "upload_url": format!("{}/repos/acme/widget/releases/99/assets{{?name,label}}", api.api()),
            }),
        ),
    );
    dir
}

#[test]
fn publish_comma_files_matches_space_separated() {
    let api = PreviewServer::new(true);
    let work = fresh_dir("velnor-ci-publish-comma", "work");
    let dir = setup_publish_dir_and_server(work.path(), &api);
    let dir_arg = dir.to_str().unwrap_or_else(|| unreachable!());
    let comma_pub = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[("GITHUB_TOKEN", TOKEN), ("GITHUB_API_URL", api.api())],
        &[
            "release",
            "publish",
            "--repo",
            "acme/widget",
            "--tag",
            "v0.7.0",
            "--app",
            "acme-bot",
            "--dir",
            dir_arg,
            "a.tar.gz,b.tar.gz",
        ],
    );
    let space_pub = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[("GITHUB_TOKEN", TOKEN), ("GITHUB_API_URL", api.api())],
        &[
            "release",
            "publish",
            "--repo",
            "acme/widget",
            "--tag",
            "v0.7.0",
            "--app",
            "acme-bot",
            "--dir",
            dir_arg,
            "a.tar.gz",
            "b.tar.gz",
        ],
    );
    assert!(comma_pub.success, "stderr={}", comma_pub.stderr);
    assert_eq!(comma_pub.stdout, space_pub.stdout);
}

#[test]
fn publish_comma_files_rejects_bad_names_and_conflicts_with_no_files() {
    let api = PreviewServer::new(true);
    let work = fresh_dir("velnor-ci-publish-bad-comma", "work");
    for bad_files in ["a.tar.gz,../x", "a.tar.gz,,COMMIT", ",a.tar.gz"] {
        let bad_name = run_ci(
            work.path(),
            "/usr/bin:/bin",
            &[("GITHUB_TOKEN", TOKEN), ("GITHUB_API_URL", api.api())],
            &[
                "release",
                "publish",
                "--repo",
                "acme/widget",
                "--tag",
                "v0.7.0",
                "--app",
                "acme-bot",
                bad_files,
            ],
        );
        assert_eq!(bad_name.code, Some(2), "{bad_files}");
    }

    let conflict = run_ci(
        work.path(),
        "/usr/bin:/bin",
        &[("GITHUB_TOKEN", TOKEN), ("GITHUB_API_URL", api.api())],
        &[
            "release",
            "publish",
            "--repo",
            "acme/widget",
            "--tag",
            "v0.7.0",
            "--app",
            "acme-bot",
            "--no-files",
            "a.tar.gz,b.tar.gz",
        ],
    );
    assert_eq!(conflict.code, Some(2));
    assert_eq!(api.requests().len(), 0);
}
