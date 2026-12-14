// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::json;

use super::server::{
    COMMIT, GH_VERSION, HEAD_OTHER, MockReply, OLD_COMMIT, PreviewServer, THIRD_COMMIT, TOKEN,
    release_json, run_ci, setup_mise_shim,
};
use crate::support::fresh_dir;

fn b64_wrapped(text: &str) -> String {
    let encoded = STANDARD.encode(text.as_bytes());
    let mut out = String::new();
    for chunk in encoded.as_bytes().chunks(60) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or_else(|e| unreachable!("{e}")));
        out.push('\n');
    }
    out
}

fn setup_prune_tap_server() -> (PreviewServer, String, String, String, String) {
    let server = PreviewServer::new(true);
    let kept_tag = format!("preview-{COMMIT}");
    let pinned_tag = format!("preview-{OLD_COMMIT}");
    let unpinned_tag = format!("preview-{THIRD_COMMIT}");
    let orphan_pinned_tag = format!("preview-{HEAD_OTHER}");

    server.sticky(
        "GET",
        "/repos/acme/widget/git/matching-refs/tags/preview-",
        MockReply::json(
            200,
            &json!([
                {"ref": format!("refs/tags/{kept_tag}")},
                {"ref": format!("refs/tags/{pinned_tag}")},
                {"ref": format!("refs/tags/{unpinned_tag}")},
                {"ref": format!("refs/tags/{orphan_pinned_tag}")},
            ]),
        ),
    );
    server.sticky(
        "GET",
        "/repos/acme/widget/releases?per_page=100&page=1",
        MockReply::json(
            200,
            &json!([
                release_json(
                    101,
                    &kept_tag,
                    &format!("0.7.0-preview.3+{}", &COMMIT[..7]),
                    false,
                    true,
                    "2026-01-03T00:00:00Z",
                    Some("2026-01-03T00:00:00Z"),
                    ("github-actions[bot]", "Bot")
                ),
                release_json(
                    102,
                    &pinned_tag,
                    &format!("0.7.0-preview.2+{}", &OLD_COMMIT[..7]),
                    false,
                    true,
                    "2020-01-02T00:00:00Z",
                    Some("2020-01-02T00:00:00Z"),
                    ("github-actions[bot]", "Bot")
                ),
                release_json(
                    103,
                    &unpinned_tag,
                    &format!("0.7.0-preview.1+{}", &THIRD_COMMIT[..7]),
                    false,
                    true,
                    "2020-01-01T00:00:00Z",
                    Some("2020-01-01T00:00:00Z"),
                    ("github-actions[bot]", "Bot")
                ),
            ]),
        ),
    );
    server.sticky(
        "GET",
        &format!("/repos/acme/widget/git/ref/tags/{unpinned_tag}"),
        MockReply::json(
            200,
            &json!({"object": {"type": "commit", "sha": THIRD_COMMIT}}),
        ),
    );
    server.sticky(
        "DELETE",
        "/repos/acme/widget/releases/103",
        MockReply::raw(204, vec![], vec![]),
    );
    server.sticky(
        "DELETE",
        &format!("/repos/acme/widget/git/refs/tags/{unpinned_tag}"),
        MockReply::raw(204, vec![], vec![]),
    );
    server.sticky(
        "GET",
        &format!("/repos/acme/widget/git/ref/tags/{orphan_pinned_tag}"),
        MockReply::json(
            200,
            &json!({"object": {"type": "commit", "sha": HEAD_OTHER}}),
        ),
    );
    configure_tap_routes(&server, &pinned_tag, &orphan_pinned_tag, &kept_tag);
    (
        server,
        kept_tag,
        pinned_tag,
        unpinned_tag,
        orphan_pinned_tag,
    )
}

fn configure_tap_routes(
    server: &PreviewServer,
    pinned_tag: &str,
    orphan_pinned_tag: &str,
    kept_tag: &str,
) {
    let default_branch = "release/#&x";
    let main_commit = "1111111111111111111111111111111111111111";
    let pr_commit = "2222222222222222222222222222222222222222";
    let main_blob = "3333333333333333333333333333333333333333";
    let pr_blob = "4444444444444444444444444444444444444444";
    let pr_alpha_blob = "5555555555555555555555555555555555555555";

    server.sticky(
        "GET",
        "/repos/acme/homebrew-tap",
        MockReply::json(200, &json!({"id": 2, "default_branch": default_branch})),
    );
    server.sticky(
        "GET",
        "/repos/acme/homebrew-tap/pulls?state=open&sort=created&direction=asc&per_page=100&page=1",
        MockReply::json(200, &json!([{"number": 7, "head": {"sha": pr_commit}}])),
    );
    server.sticky(
        "GET",
        "/repos/acme/homebrew-tap/branches/release%2F%23%26x",
        MockReply::json(
            200,
            &json!({"name": default_branch, "commit": {"sha": main_commit}}),
        ),
    );
    server.sticky(
        "GET",
        &format!("/repos/acme/homebrew-tap/git/trees/{main_commit}?recursive=1"),
        MockReply::json(
            200,
            &json!({
                "truncated": false,
                "tree": [{"path": "Formula/widget.rb", "mode": "100644", "type": "blob", "sha": main_blob}]
            }),
        ),
    );
    server.sticky(
        "GET",
        &format!("/repos/acme/homebrew-tap/git/trees/{pr_commit}?recursive=1"),
        MockReply::json(
            200,
            &json!({
                "truncated": false,
                "tree": [
                    {"path": "Formula/alpha-preview.rb", "mode": "100644", "type": "blob", "sha": pr_alpha_blob},
                    {"path": "Formula/beta-preview.rb", "mode": "100644", "type": "blob", "sha": pr_blob}
                ]
            }),
        ),
    );
    let main_rb = format!(
        "class Widget < Formula\n  url \"https://GITHUB.COM/ACME/WIDGET/releases/download/{pinned_tag}/widget.tar.gz\"\nend\n"
    );
    let pr_alpha_rb = format!(
        "class AlphaPreview < Formula\n  url \"https://github.com/acme/widget/releases/download/{kept_tag}/widget.tar.gz\"\nend\n"
    );
    let pr_rb = format!(
        "class BetaPreview < Formula\n  url \"https://github.com/acme/widget/releases/download/{orphan_pinned_tag}/widget.tar.gz\"\nend\n"
    );
    server.sticky(
        "GET",
        &format!("/repos/acme/homebrew-tap/git/blobs/{main_blob}"),
        MockReply::json(
            200,
            &json!({"encoding": "base64", "size": main_rb.len(), "content": b64_wrapped(&main_rb)}),
        ),
    );
    server.sticky(
        "GET",
        &format!("/repos/acme/homebrew-tap/git/blobs/{pr_alpha_blob}"),
        MockReply::json(
            200,
            &json!({"encoding": "base64", "size": pr_alpha_rb.len(), "content": b64_wrapped(&pr_alpha_rb)}),
        ),
    );
    server.sticky(
        "GET",
        &format!("/repos/acme/homebrew-tap/git/blobs/{pr_blob}"),
        MockReply::json(
            200,
            &json!({"encoding": "base64", "size": pr_rb.len(), "content": b64_wrapped(&pr_rb)}),
        ),
    );
}

pub(super) fn run_prune_preserves_tap_pins() {
    let (server, kept_tag, pinned_tag, unpinned_tag, orphan_pinned_tag) = setup_prune_tap_server();
    let (_shim, path_env, _) = setup_mise_shim("tap-e2e");
    let work = fresh_dir("velnor-ci-preview-tap", "work");
    let run = run_ci(
        work.path(),
        &path_env,
        &[
            ("GITHUB_TOKEN", TOKEN),
            ("GITHUB_API_URL", server.api()),
            ("VELNOR_GH_VERSION", GH_VERSION),
        ],
        &[
            "release",
            "prune-previews",
            "--repo",
            "acme/widget",
            "--keep",
            "1",
            "--tap",
            "acme/homebrew-tap",
        ],
    );
    assert!(run.success, "stderr={}", run.stderr);
    assert!(
        run.stdout
            .contains(&format!("deleted release {unpinned_tag}"))
    );
    assert!(run.stdout.contains(&format!("deleted tag {unpinned_tag}")));
    assert!(
        run.stdout
            .contains(&format!("skip tag {pinned_tag}: the tap references it"))
    );
    assert!(run.stdout.contains(&format!(
        "skip tag {orphan_pinned_tag}: the tap references it"
    )));
    let deletes: Vec<String> = server
        .mutating_requests()
        .into_iter()
        .map(|req| format!("{} {}", req.method, req.target))
        .collect();
    assert_eq!(
        deletes,
        vec![
            "DELETE /repos/acme/widget/releases/103".to_owned(),
            format!("DELETE /repos/acme/widget/git/refs/tags/{unpinned_tag}"),
        ]
    );
    assert!(
        !server
            .requests()
            .iter()
            .any(
                |req| (req.target.contains(&kept_tag) || req.target.contains(&orphan_pinned_tag))
                    && req.method == "DELETE"
            )
    );
}
