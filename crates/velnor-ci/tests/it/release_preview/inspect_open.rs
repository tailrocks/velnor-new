// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use velnor_ci::github::{GitHub, Repo};
use velnor_ci::release::PlainName;
use velnor_ci::release_preview::{
    PreviewState, inspect_preview, open_preview, preview_commit, preview_tag, preview_version,
};
use velnor_release::PreviewVersion;

use super::fake::{COMMIT_A, COMMIT_B, FakePreviewApi, FakeRelease, repo, tag_of};

fn version_a() -> PreviewVersion {
    PreviewVersion::parse("0.7.0-preview.3+aaaaaaa").unwrap_or_else(|e| unreachable!("{e}"))
}

fn archives() -> Vec<String> {
    vec!["widget-linux-x64.tar.gz".to_owned()]
}

#[test]
fn draft_validation_refuses_bad_author_flag_and_name() {
    let r = repo();
    for (author, prerelease, expected_name) in [
        ("other-user", true, "0.7.0-preview.3+aaaaaaa"),
        ("github-actions[bot]", false, "0.7.0-preview.3+aaaaaaa"),
        ("github-actions[bot]", true, "0.7.0-preview.2+aaaaaaa"),
    ] {
        let api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
        api.state().releases.push(FakeRelease {
            id: 50,
            tag_name: tag_of(COMMIT_A),
            name: Some(expected_name.to_owned()),
            draft: true,
            prerelease,
            created_at: "2026-12-01T00:00:00Z".to_owned(),
            published_at: None,
            author_login: Some(author.to_owned()),
            author_type: Some("Bot".to_owned()),
            assets: Vec::new(),
        });
        assert!(
            open_preview(&api, &api, &api, &r, COMMIT_A, &version_a(), &archives()).is_err(),
            "{author} {prerelease} {expected_name}"
        );
        assert_eq!(api.state().posts, Vec::<(String, String)>::new());
    }
}

#[test]
fn open_preview_writes_ref_then_draft_reuses_draft() {
    let r = repo();
    let fresh = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    let opened = open_preview(
        &fresh,
        &fresh,
        &fresh,
        &r,
        COMMIT_A,
        &version_a(),
        &archives(),
    )
    .expect("fresh open");
    assert_eq!(opened.state, PreviewState::Open);
    {
        let st = fresh.state();
        assert_eq!(st.posts.len(), 2);
        assert_eq!(st.posts[0].0, "/repos/acme/widget/git/refs");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&st.posts[0].1).ok(),
            Some(serde_json::json!({
                "ref": format!("refs/tags/{}", tag_of(COMMIT_A)),
                "sha": COMMIT_A,
            }))
        );
        assert_eq!(st.posts[1].0, "/repos/acme/widget/releases");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&st.posts[1].1).ok(),
            Some(serde_json::json!({
                "tag_name": tag_of(COMMIT_A),
                "target_commitish": COMMIT_A,
                "name": "0.7.0-preview.3+aaaaaaa",
                "body": format!("Built from {COMMIT_A}."),
                "draft": true,
                "prerelease": true,
            }))
        );
    }

    let reused = open_preview(
        &fresh,
        &fresh,
        &fresh,
        &r,
        COMMIT_A,
        &version_a(),
        &archives(),
    )
    .expect("reuse draft");
    assert_eq!(reused.state, PreviewState::Open);
    assert_eq!(fresh.state().posts.len(), 2);

    let ref_err_api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    ref_err_api.state().refuse_ref_create = Some("protected tag".to_owned());
    assert!(
        open_preview(
            &ref_err_api,
            &ref_err_api,
            &ref_err_api,
            &r,
            COMMIT_A,
            &version_a(),
            &archives()
        )
        .is_err()
    );
    assert_eq!(ref_err_api.state().posts.len(), 1);
}

fn listed_drafts(api: &FakePreviewApi) -> Vec<String> {
    let body = api
        .get("/repos/acme/widget/releases?per_page=100&page=1")
        .unwrap_or_else(|e| unreachable!("{e}"));
    let listed: Vec<serde_json::Value> =
        serde_json::from_str(&body).unwrap_or_else(|e| unreachable!("{e}"));
    listed
        .iter()
        .filter(|release| release["draft"] == true)
        .filter_map(|release| release["tag_name"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn open_preview_reports_open_only_once_the_draft_is_listed() {
    let r = repo();
    let lagging = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    lagging.state().stale_lists_after_create = 5;
    let opened = open_preview(
        &lagging,
        &lagging,
        &lagging,
        &r,
        COMMIT_A,
        &version_a(),
        &archives(),
    )
    .expect("open after the listing catches up");
    assert_eq!(opened.state, PreviewState::Open);
    assert!(lagging.state().draft_listed);
    assert_eq!(listed_drafts(&lagging), vec![tag_of(COMMIT_A)]);
    assert_eq!(
        lagging
            .state()
            .posts
            .iter()
            .filter(|(path, _)| path.ends_with("/releases"))
            .count(),
        1
    );
}

#[test]
fn open_preview_fails_naming_the_tag_when_the_draft_is_never_listed() {
    let r = repo();
    let lagging = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    lagging.state().stale_lists_after_create = usize::MAX;
    let error = open_preview(
        &lagging,
        &lagging,
        &lagging,
        &r,
        COMMIT_A,
        &version_a(),
        &archives(),
    )
    .expect_err("a draft that is never listed");
    assert!(error.to_string().contains(&tag_of(COMMIT_A)), "{error}");
    let waited = lagging.state().waited;
    assert!(
        waited >= Duration::from_secs(30) && waited <= Duration::from_secs(60),
        "{waited:?}"
    );
    assert!(lagging.state().releases.is_empty());

    {
        let mut st = lagging.state();
        st.stale_lists_after_create = 0;
        st.hidden_release = None;
    }
    let reopened = open_preview(
        &lagging,
        &lagging,
        &lagging,
        &r,
        COMMIT_A,
        &version_a(),
        &archives(),
    )
    .expect("open once the listing has caught up");
    assert_eq!(reopened.state, PreviewState::Open);
    assert_eq!(listed_drafts(&lagging), vec![tag_of(COMMIT_A)]);
}

#[test]
fn open_preview_does_not_take_another_draft_with_the_tag_for_its_own() {
    let r = repo();
    let lagging = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    {
        let mut st = lagging.state();
        st.stale_lists_after_create = usize::MAX;
        st.inject_on_ref_lookup = Some(FakeRelease {
            id: 500,
            tag_name: tag_of(COMMIT_A),
            name: Some(version_a().to_string()),
            draft: true,
            prerelease: true,
            created_at: "2026-12-01T00:00:00Z".to_owned(),
            published_at: None,
            author_login: Some("github-actions[bot]".to_owned()),
            author_type: Some("Bot".to_owned()),
            assets: Vec::new(),
        });
    }
    let error = open_preview(
        &lagging,
        &lagging,
        &lagging,
        &r,
        COMMIT_A,
        &version_a(),
        &archives(),
    )
    .expect_err("only another draft with the tag is listed");
    assert!(error.to_string().contains(&tag_of(COMMIT_A)), "{error}");
    let left: Vec<u64> = lagging
        .state()
        .releases
        .iter()
        .map(|release| release.id)
        .collect();
    assert_eq!(left, vec![500]);
}

#[test]
fn open_preview_reports_both_failures_when_the_unlisted_draft_cannot_be_deleted() {
    let r = repo();
    let lagging = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    {
        let mut st = lagging.state();
        st.stale_lists_after_create = usize::MAX;
        st.refuse_release_delete = Some("http status: 403".to_owned());
    }
    let error = open_preview(
        &lagging,
        &lagging,
        &lagging,
        &r,
        COMMIT_A,
        &version_a(),
        &archives(),
    )
    .expect_err("an unlisted draft that cannot be deleted");
    let left: Vec<u64> = lagging
        .state()
        .releases
        .iter()
        .map(|release| release.id)
        .collect();
    let [id] = left.as_slice() else {
        unreachable!("the draft stays: {left:?}");
    };
    let text = error.to_string();
    assert!(text.contains(&tag_of(COMMIT_A)), "{text}");
    assert!(text.contains(&format!("({id})")), "{text}");
    assert!(text.contains("deleting draft"), "{text}");
    assert!(text.contains("http status: 403"), "{text}");
}

#[test]
fn inspect_superseded_encodes_branch_with_fragment_and_hashes() {
    let r = repo();
    let superseded = FakePreviewApi::new("acme/widget", "release#canary", COMMIT_B);
    superseded.state().releases.push(FakeRelease {
        id: 51,
        tag_name: tag_of(COMMIT_A),
        name: Some("0.7.0-preview.3+aaaaaaa".to_owned()),
        draft: true,
        prerelease: true,
        created_at: "2026-12-01T00:00:00Z".to_owned(),
        published_at: None,
        author_login: Some("github-actions[bot]".to_owned()),
        author_type: Some("Bot".to_owned()),
        assets: Vec::new(),
    });
    let outcome = inspect_preview(
        &superseded,
        &superseded,
        &superseded,
        &r,
        COMMIT_A,
        &archives(),
        None,
    )
    .expect("superseded");
    assert_eq!(outcome.state, PreviewState::Superseded);
    assert_eq!(superseded.state().posts, Vec::<(String, String)>::new());
    assert!(
        superseded
            .state()
            .requests
            .iter()
            .any(|(m, p)| m == "GET" && p == "/repos/acme/widget/branches/release%23canary")
    );
}

#[test]
fn preview_version_computes_and_refuses_invalid_family_versions() {
    let ok_meta = vec![r#"{"packages":[{"name":"app","version":"0.7.0"}]}"#.to_owned()];
    let pkgs = vec!["app".to_owned()];
    let pv = preview_version(&ok_meta, &pkgs, 3, COMMIT_A).expect("valid");
    assert_eq!(pv.to_string(), "0.7.0-preview.3+aaaaaaa");
    assert_eq!(preview_commit(&tag_of(COMMIT_A)), Some(COMMIT_A));
    assert_eq!(preview_commit("preview-abc"), None);
    assert_eq!(
        PlainName::tag(&tag_of(COMMIT_A)).ok().as_ref(),
        Some(&preview_tag(COMMIT_A).unwrap_or_else(|e| unreachable!("{e}")))
    );
    assert!(Repo::parse("acme/widget").is_ok());
    let rc_meta = vec![r#"{"packages":[{"name":"app","version":"0.7.0-rc.1"}]}"#.to_owned()];
    assert!(preview_version(&rc_meta, &pkgs, 3, COMMIT_A).is_err());
}
