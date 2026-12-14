// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use velnor_ci::release_preview::{
    PreviewState, inspect_preview, lines, lookup_tag_commit, open_preview,
    preview_attestation_argv, preview_tag,
};
use velnor_release::PreviewVersion;

use super::fake::{
    COMMIT_A, COMMIT_B, FakeAsset, FakePreviewApi, FakeRef, TAG_OBJECT_SHA, repo, tag_of,
};

fn version_a() -> PreviewVersion {
    PreviewVersion::parse("0.7.0-preview.3+aaaaaaa").unwrap_or_else(|e| unreachable!("{e}"))
}

fn archives() -> Vec<String> {
    vec!["widget-linux-x64.tar.gz".to_owned()]
}

fn setup_published(api: &FakePreviewApi, title: &str, version_bytes: &[u8]) {
    let tag = tag_of(COMMIT_A);
    let release_id = api.add_published_preview(
        &tag,
        title,
        "2026-12-01T00:00:00Z",
        Some("2026-12-01T00:05:00Z"),
        COMMIT_A,
        &["widget-linux-x64.tar.gz"],
    );
    let mut st = api.state();
    let version_id = st
        .releases
        .iter()
        .find(|r| r.id == release_id)
        .and_then(|r| r.assets.iter().find(|a| a.name == "VERSION"))
        .map_or_default(|a| a.id);
    st.asset_bytes.insert(version_id, version_bytes.to_vec());
}

#[test]
fn inspect_and_open_published_preview_returns_published_with_no_writes() {
    let api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    let bytes = b"0.7.0-preview.3+aaaaaaa\n";
    setup_published(&api, "0.7.0-preview.3+aaaaaaa", bytes);

    let r = repo();
    let inspected =
        inspect_preview(&api, &api, &api, &r, COMMIT_A, &archives(), None).expect("published");
    assert_eq!(inspected.state, PreviewState::Published);
    assert_eq!(inspected.tag.as_str(), tag_of(COMMIT_A));
    assert_eq!(
        lines(&inspected),
        format!("tag={}\nstate=published\n", tag_of(COMMIT_A))
    );

    let opened = open_preview(&api, &api, &api, &r, COMMIT_A, &version_a(), &archives())
        .expect("open on published");
    assert_eq!(opened.state, PreviewState::Published);

    let st = api.state();
    assert_eq!(
        st.posts,
        Vec::<(String, String)>::new(),
        "posts={:?}",
        st.posts
    );
    assert_eq!(st.verifier_calls.len(), 2);
    assert_eq!(
        st.verifier_calls[0],
        (
            "acme/widget".to_owned(),
            bytes.to_vec(),
            "main".to_owned(),
            COMMIT_A.to_owned()
        )
    );
    assert_eq!(
        preview_attestation_argv(&r, Path::new("/tmp/x/VERSION"), "main", COMMIT_A),
        vec![
            "attestation",
            "verify",
            "/tmp/x/VERSION",
            "--repo",
            "acme/widget",
            "--signer-workflow",
            "acme/widget/.github/workflows/preview.yml",
            "--source-ref",
            "refs/heads/main",
            "--source-digest",
            COMMIT_A,
            "--signer-digest",
            COMMIT_A,
            "--deny-self-hosted-runners",
        ]
    );
}

#[test]
fn published_preview_ref_and_asset_refusals_emit_distinct_errors_with_no_writes() {
    let r = repo();
    let missing_ref_api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    setup_published(
        &missing_ref_api,
        "0.7.0-preview.3+aaaaaaa",
        b"0.7.0-preview.3+aaaaaaa\n",
    );
    missing_ref_api.state().refs.clear();
    let err = inspect_preview(
        &missing_ref_api,
        &missing_ref_api,
        &missing_ref_api,
        &r,
        COMMIT_A,
        &archives(),
        None,
    )
    .expect_err("missing ref");
    assert!(err.to_string().contains("tag ref is missing"), "{err}");
    assert_eq!(
        missing_ref_api.state().posts,
        Vec::<(String, String)>::new()
    );

    let wrong_ref_api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    setup_published(
        &wrong_ref_api,
        "0.7.0-preview.3+aaaaaaa",
        b"0.7.0-preview.3+aaaaaaa\n",
    );
    wrong_ref_api
        .state()
        .refs
        .insert(tag_of(COMMIT_A), FakeRef::commit(COMMIT_B));
    let err = inspect_preview(
        &wrong_ref_api,
        &wrong_ref_api,
        &wrong_ref_api,
        &r,
        COMMIT_A,
        &archives(),
        None,
    )
    .expect_err("wrong ref");
    assert!(err.to_string().contains(COMMIT_B), "{err}");

    for missing_asset in ["SHA256SUMS", "VERSION", "widget-linux-x64.tar.gz"] {
        let api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
        setup_published(
            &api,
            "0.7.0-preview.3+aaaaaaa",
            b"0.7.0-preview.3+aaaaaaa\n",
        );
        api.state().releases[0]
            .assets
            .retain(|asset| asset.name != missing_asset);
        let err = inspect_preview(&api, &api, &api, &r, COMMIT_A, &archives(), None)
            .expect_err("missing");
        assert!(
            err.to_string()
                .contains(&format!("lacks the asset {missing_asset}")),
            "{err}"
        );
    }

    let dup_api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    setup_published(
        &dup_api,
        "0.7.0-preview.3+aaaaaaa",
        b"0.7.0-preview.3+aaaaaaa\n",
    );
    dup_api.state().releases[0].assets.push(FakeAsset {
        id: 9999,
        name: "VERSION".to_owned(),
        state: "uploaded".to_owned(),
    });
    let err = inspect_preview(
        &dup_api,
        &dup_api,
        &dup_api,
        &r,
        COMMIT_A,
        &archives(),
        None,
    )
    .expect_err("dup");
    assert!(
        err.to_string().contains("holds the asset VERSION twice"),
        "{err}"
    );
}

#[test]
fn published_preview_title_and_version_asset_refusals_make_zero_writes() {
    let r = repo();
    let bad_flag = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    setup_published(
        &bad_flag,
        "0.7.0-preview.3+aaaaaaa",
        b"0.7.0-preview.3+aaaaaaa\n",
    );
    bad_flag.state().releases[0].prerelease = false;
    let err = inspect_preview(
        &bad_flag,
        &bad_flag,
        &bad_flag,
        &r,
        COMMIT_A,
        &archives(),
        None,
    )
    .expect_err("prerelease=false");
    assert!(err.to_string().contains("not a pre-release"), "{err}");

    let bad_name = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    setup_published(&bad_name, "v1.0.0", b"0.7.0-preview.3+aaaaaaa\n");
    let err = inspect_preview(
        &bad_name,
        &bad_name,
        &bad_name,
        &r,
        COMMIT_A,
        &archives(),
        None,
    )
    .expect_err("bad name");
    assert!(
        err.to_string().contains("not a preview version of"),
        "{err}"
    );

    let two_rows = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    setup_published(
        &two_rows,
        "0.7.0-preview.3+aaaaaaa",
        b"0.7.0-preview.3+aaaaaaa\n",
    );
    let duplicate_row = two_rows.state().releases[0].clone();
    two_rows.state().releases.push(duplicate_row);
    let err = inspect_preview(
        &two_rows,
        &two_rows,
        &two_rows,
        &r,
        COMMIT_A,
        &archives(),
        None,
    )
    .expect_err("two rows");
    assert!(err.to_string().contains("2 releases have the tag"), "{err}");

    for bad_bytes in [
        "x".repeat(129).into_bytes(),
        b"0.7.0-preview.3+aaaaaaa\n0.7.0-preview.3+aaaaaaa\n".to_vec(),
        b"0.7.0-preview.3+bbbbbbb\n".to_vec(),
        b"0.7.0-preview.4+aaaaaaa\n".to_vec(),
    ] {
        let api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
        setup_published(&api, "0.7.0-preview.3+aaaaaaa", &bad_bytes);
        assert!(
            inspect_preview(&api, &api, &api, &r, COMMIT_A, &archives(), None).is_err(),
            "{bad_bytes:?}"
        );
        assert!(
            open_preview(&api, &api, &api, &r, COMMIT_A, &version_a(), &archives()).is_err(),
            "{bad_bytes:?}"
        );
        assert_eq!(api.state().posts, Vec::<(String, String)>::new());
    }

    let mismatch_expected = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    setup_published(
        &mismatch_expected,
        "0.7.0-preview.2+aaaaaaa",
        b"0.7.0-preview.2+aaaaaaa\n",
    );
    assert!(
        open_preview(
            &mismatch_expected,
            &mismatch_expected,
            &mismatch_expected,
            &r,
            COMMIT_A,
            &version_a(),
            &archives(),
        )
        .is_err()
    );
    assert_eq!(
        mismatch_expected.state().posts,
        Vec::<(String, String)>::new()
    );
}

pub(super) fn run_unattested_version_is_refused() {
    let r = repo();
    let api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    let bytes = b"0.7.0-preview.3+aaaaaaa\n";
    setup_published(&api, "0.7.0-preview.3+aaaaaaa", bytes);
    api.state().verifier_error = Some("no attestation found".to_owned());

    let err = inspect_preview(&api, &api, &api, &r, COMMIT_A, &archives(), None)
        .err()
        .unwrap_or_else(|| unreachable!("expected unattested inspect"));
    assert!(
        err.to_string()
            .contains("the VERSION asset is not attested by the preview workflow"),
        "{err}"
    );
    let err2 = open_preview(&api, &api, &api, &r, COMMIT_A, &version_a(), &archives())
        .err()
        .unwrap_or_else(|| unreachable!("expected unattested open"));
    assert!(
        err2.to_string()
            .contains("the VERSION asset is not attested by the preview workflow"),
        "{err2}"
    );
    let st = api.state();
    assert_eq!(st.posts, Vec::<(String, String)>::new());
    assert_eq!(st.verifier_calls.len(), 2);
    assert_eq!(st.verifier_calls[0].1, bytes);
    assert_eq!(st.verifier_calls[0].2, "main");
    assert_eq!(st.verifier_calls[0].3, COMMIT_A);
}

pub(super) fn run_annotated_tag_object_missing_is_an_error() {
    let r = repo();
    let tag = preview_tag(COMMIT_A).unwrap_or_else(|e| unreachable!("{e}"));
    let missing_api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    assert_eq!(lookup_tag_commit(&missing_api, &r, &tag), Ok(None));

    let api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    setup_published(
        &api,
        "0.7.0-preview.3+aaaaaaa",
        b"0.7.0-preview.3+aaaaaaa\n",
    );
    api.state().refs.insert(
        tag.to_string(),
        FakeRef {
            kind: "tag".to_owned(),
            sha: TAG_OBJECT_SHA.to_owned(),
            tag_object: None,
            missing_tag_object: true,
            delete_status: None,
            drop_on_422: false,
        },
    );
    "2026-11-01T00:00:00Z".clone_into(&mut api.state().releases[0].created_at);
    api.state().releases[0].published_at = Some("2026-11-01T00:05:00Z".to_owned());
    api.add_published_preview(
        &tag_of(COMMIT_B),
        "0.7.0-preview.4+bbbbbbb",
        "2026-12-01T00:00:00Z",
        Some("2026-12-01T00:05:00Z"),
        COMMIT_B,
        &["widget-linux-x64.tar.gz"],
    );

    assert!(lookup_tag_commit(&api, &r, &tag).is_err());
    assert!(inspect_preview(&api, &api, &api, &r, COMMIT_A, &archives(), None).is_err());
    assert!(
        velnor_ci::release_preview::prune_previews(
            &api,
            &r,
            1,
            &std::collections::BTreeSet::new(),
            &velnor_ci::release_preview::NoPins,
            1_800_000_000,
        )
        .is_err()
    );
    assert_eq!(api.state().deletes, Vec::<String>::new());
}
