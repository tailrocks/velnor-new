// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_ci::release_preview::{NoPins, PREVIEW_GRACE_SECONDS, prune_previews};

use super::fake::{
    COMMIT_A, COMMIT_B, COMMIT_C, COMMIT_D, COMMIT_E, FakePreviewApi, FakeRef, FakeRelease, repo,
    tag_of,
};

const NOW: i64 = 1_800_000_000;
const OLD_CREATED: &str = "2026-12-01T00:00:00Z";
const OLD_PUBLISHED: &str = "2026-12-01T00:05:00Z";

fn iso_at(unix: i64) -> String {
    let day = velnor_ci::time::date_text(unix);
    let secs = unix.rem_euclid(86_400);
    format!(
        "{day}T{:02}:{:02}:{:02}Z",
        secs / 3_600,
        (secs % 3_600) / 60,
        secs % 60
    )
}

fn plain_release(id: u64, tag: &str, draft: bool, prerelease: bool) -> FakeRelease {
    FakeRelease {
        id,
        tag_name: tag.to_owned(),
        name: Some(tag.to_owned()),
        draft,
        prerelease,
        created_at: OLD_CREATED.to_owned(),
        published_at: Some(OLD_PUBLISHED.to_owned()),
        author_login: None,
        author_type: None,
        assets: Vec::new(),
    }
}

fn seed_never_touch_fixture(api: &FakePreviewApi) {
    let commits = [COMMIT_A, COMMIT_B, COMMIT_C, COMMIT_D, COMMIT_E];
    for (idx, sha) in commits.iter().enumerate() {
        let ts = iso_at(
            NOW - 200_000 + i64::try_from(idx).unwrap_or_else(|e| unreachable!("{e}")) * 1_000,
        );
        api.add_published_preview(
            &tag_of(sha),
            &format!("0.1.0-preview.{}+{}", idx + 1, &sha[..7]),
            &ts,
            Some(&ts),
            sha,
            &["a.tar.gz"],
        );
    }
    let mut st = api.state();
    st.releases.push(plain_release(500, "v1.0.0", false, false));
    st.refs
        .insert("v1.0.0".to_owned(), FakeRef::commit(COMMIT_A));
    st.releases
        .push(plain_release(501, "tools-v0.1.9", false, true));
    st.refs
        .insert("tools-v0.1.9".to_owned(), FakeRef::commit(COMMIT_A));
    st.releases.push(plain_release(
        502,
        &format!("preview-{}", "1".repeat(40)),
        true,
        true,
    ));
    st.releases
        .push(plain_release(503, "preview-abc", false, true));
    let non_pre_tag = format!("preview-{}", "2".repeat(40));
    st.releases
        .push(plain_release(504, &non_pre_tag, false, false));
    st.refs
        .insert(non_pre_tag, FakeRef::commit(&"2".repeat(40)));
    let orphan = format!("preview-{}", "3".repeat(40));
    st.refs.insert(orphan, FakeRef::commit(&"3".repeat(40)));
}

pub(super) fn run_prune_never_touches_another_tag() {
    let api = FakePreviewApi::new("acme/widget", "main", COMMIT_E);
    seed_never_touch_fixture(&api);

    let report = prune_previews(&api, &repo(), 2, &BTreeSet::new(), &NoPins, NOW)
        .unwrap_or_else(|e| unreachable!("{e}"));
    for old in [COMMIT_A, COMMIT_B, COMMIT_C] {
        let tag = tag_of(old);
        assert!(
            report.contains(&format!("deleted release {tag}")),
            "{report}"
        );
        assert!(report.contains(&format!("deleted tag {tag}")), "{report}");
        let rel_pos = api
            .state()
            .deletes
            .iter()
            .position(|path| path.contains("/releases/"))
            .unwrap_or(usize::MAX);
        let tag_pos = api
            .state()
            .deletes
            .iter()
            .position(|path| path.ends_with(&format!("/git/refs/tags/{tag}")))
            .unwrap_or(0);
        assert!(rel_pos < tag_pos, "release delete must precede tag delete");
    }
    let orphan = format!("preview-{}", "3".repeat(40));
    assert!(
        report.contains(&format!("deleted tag {orphan}")),
        "{report}"
    );

    let st = api.state();
    for kept in [
        "preview-abc",
        "v1.0.0",
        "tools-v0.1.9",
        &format!("preview-{}", "1".repeat(40)),
        &format!("preview-{}", "2".repeat(40)),
    ] {
        assert!(st.releases.iter().any(|r| r.tag_name == kept), "{kept}");
    }
    for kept_ref in [
        "v1.0.0",
        "tools-v0.1.9",
        &format!("preview-{}", "2".repeat(40)),
        &tag_of(COMMIT_D),
        &tag_of(COMMIT_E),
    ] {
        assert!(st.refs.contains_key(kept_ref), "{kept_ref}");
    }
    drop(st);

    let before = api.state().deletes.len();
    let second = prune_previews(&api, &repo(), 2, &BTreeSet::new(), &NoPins, NOW)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(second, "nothing to prune\n");
    assert_eq!(api.state().deletes.len(), before);
}

#[test]
fn prune_lists_over_hundred_matching_refs_in_single_get() {
    let api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    let orphan_sha = format!("ff{}", "0".repeat(38));
    let orphan_tag = format!("preview-{orphan_sha}");
    {
        let mut st = api.state();
        for index in 0..100usize {
            let sha = format!("{index:040x}");
            let tag = format!("preview-{sha}");
            st.refs.insert(tag.clone(), FakeRef::commit(&sha));
            st.releases.push(FakeRelease {
                id: 1000 + index as u64,
                tag_name: tag,
                name: Some(format!("0.1.0-preview.1+{}", &sha[..7])),
                draft: true,
                prerelease: true,
                created_at: OLD_CREATED.to_owned(),
                published_at: None,
                author_login: None,
                author_type: None,
                assets: Vec::new(),
            });
        }
        st.refs
            .insert(orphan_tag.clone(), FakeRef::commit(&orphan_sha));
    }
    let report = prune_previews(&api, &repo(), 1, &BTreeSet::new(), &NoPins, NOW).expect("prune");
    assert_eq!(report, format!("deleted tag {orphan_tag}\n"));
    let matching_gets = api
        .state()
        .requests
        .iter()
        .filter(|(m, p)| m == "GET" && p == "/repos/acme/widget/git/matching-refs/tags/preview-")
        .count();
    assert_eq!(matching_gets, 1);
    assert!(!api.state().refs.contains_key(&orphan_tag));
}

#[test]
fn prune_handles_surviving_drafts_wrong_commits_and_tag_delete_statuses() {
    let api = FakePreviewApi::new("acme/widget", "main", COMMIT_B);
    let old_ts = iso_at(NOW - 200_000);
    let new_ts = iso_at(NOW - 10_000);
    let keep_tag = tag_of(COMMIT_B);
    api.add_published_preview(
        &keep_tag,
        "0.1.0-preview.5+bbbbbbb",
        &new_ts,
        Some(&new_ts),
        COMMIT_B,
        &["a.tar.gz"],
    );

    let draft_shared = tag_of(COMMIT_A);
    let rel_shared = api.add_published_preview(
        &draft_shared,
        "0.1.0-preview.1+aaaaaaa",
        &old_ts,
        Some(&old_ts),
        COMMIT_A,
        &["a.tar.gz"],
    );
    api.state().releases.push(FakeRelease {
        id: rel_shared + 100,
        tag_name: draft_shared.clone(),
        name: Some("0.1.0-preview.1+aaaaaaa".to_owned()),
        draft: true,
        prerelease: true,
        created_at: old_ts.clone(),
        published_at: None,
        author_login: None,
        author_type: None,
        assets: Vec::new(),
    });

    let wrong_rel = tag_of(COMMIT_C);
    api.add_published_preview(
        &wrong_rel,
        "0.1.0-preview.2+ccccccc",
        &old_ts,
        Some(&old_ts),
        COMMIT_D,
        &["a.tar.gz"],
    );

    let missing_ref_rel = tag_of(COMMIT_D);
    api.add_published_preview(
        &missing_ref_rel,
        "0.1.0-preview.3+ddddddd",
        &old_ts,
        Some(&old_ts),
        COMMIT_D,
        &["a.tar.gz"],
    );
    api.state().refs.remove(&missing_ref_rel);

    let orphan_wrong = format!("preview-{}", "4".repeat(40));
    let orphan_404 = format!("preview-{}", "5".repeat(40));
    let orphan_422_gone = format!("preview-{}", "6".repeat(40));
    {
        let mut st = api.state();
        st.refs
            .insert(orphan_wrong.clone(), FakeRef::commit(COMMIT_A));
        st.refs.insert(
            orphan_404.clone(),
            FakeRef {
                delete_status: Some(404),
                ..FakeRef::commit(&"5".repeat(40))
            },
        );
        st.refs.insert(
            orphan_422_gone.clone(),
            FakeRef {
                delete_status: Some(422),
                drop_on_422: true,
                ..FakeRef::commit(&"6".repeat(40))
            },
        );
    }

    let report = prune_previews(&api, &repo(), 1, &BTreeSet::new(), &NoPins, NOW).expect("prune");
    assert!(report.contains(&format!("deleted release {draft_shared}")));
    assert!(report.contains(&format!(
        "skip tag {draft_shared}: release {} still names it",
        rel_shared + 100
    )));
    assert!(api.state().refs.contains_key(&draft_shared));
    assert!(report.contains(&format!("skip tag {wrong_rel}: it is on {COMMIT_D}")));
    assert!(api.state().refs.contains_key(&wrong_rel));
    assert!(report.contains(&format!("deleted release {missing_ref_rel}")));
    assert!(!report.contains(&format!("deleted tag {missing_ref_rel}")));
    assert!(report.contains(&format!("skip tag {orphan_wrong}: it is on {COMMIT_A}")));
    assert!(report.contains(&format!("deleted tag {orphan_404}")));
    assert!(report.contains(&format!("deleted tag {orphan_422_gone}")));
}

#[test]
fn prune_retries_after_422_with_live_ref() {
    let retry_api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    let fail_orphan = format!("preview-{}", "7".repeat(40));
    retry_api.state().refs.insert(
        fail_orphan.clone(),
        FakeRef {
            delete_status: Some(422),
            drop_on_422: false,
            ..FakeRef::commit(&"7".repeat(40))
        },
    );
    assert!(prune_previews(&retry_api, &repo(), 1, &BTreeSet::new(), &NoPins, NOW).is_err());
    assert!(retry_api.state().refs.contains_key(&fail_orphan));
    retry_api
        .state()
        .refs
        .insert(fail_orphan.clone(), FakeRef::commit(&"7".repeat(40)));
    let retried =
        prune_previews(&retry_api, &repo(), 1, &BTreeSet::new(), &NoPins, NOW).expect("retry");
    assert_eq!(retried, format!("deleted tag {fail_orphan}\n"));
    let third =
        prune_previews(&retry_api, &repo(), 1, &BTreeSet::new(), &NoPins, NOW).expect("third");
    assert_eq!(third, "nothing to prune\n");
}

#[test]
fn prune_respects_grace_window_and_keep_tags() {
    let api = FakePreviewApi::new("acme/widget", "main", COMMIT_E);
    let newest = iso_at(NOW - 100);
    let two_hours = iso_at(NOW - 7_200);
    let twenty_five_hours = iso_at(NOW - PREVIEW_GRACE_SECONDS - 3_600);
    let kept_old = iso_at(NOW - 200_000);
    api.add_published_preview(
        &tag_of(COMMIT_E),
        "0.1.0-preview.5+eeeeeee",
        &newest,
        Some(&newest),
        COMMIT_E,
        &["a.tar.gz"],
    );
    api.add_published_preview(
        &tag_of(COMMIT_D),
        "0.1.0-preview.4+ddddddd",
        &two_hours,
        Some(&two_hours),
        COMMIT_D,
        &["a.tar.gz"],
    );
    api.add_published_preview(
        &tag_of(COMMIT_C),
        "0.1.0-preview.3+ccccccc",
        &kept_old,
        None,
        COMMIT_C,
        &["a.tar.gz"],
    );
    api.add_published_preview(
        &tag_of(COMMIT_B),
        "0.1.0-preview.2+bbbbbbb",
        &kept_old,
        Some(&kept_old),
        COMMIT_B,
        &["a.tar.gz"],
    );
    api.add_published_preview(
        &tag_of(COMMIT_A),
        "0.1.0-preview.1+aaaaaaa",
        &twenty_five_hours,
        Some(&twenty_five_hours),
        COMMIT_A,
        &["a.tar.gz"],
    );

    let keep_tags = BTreeSet::from([tag_of(COMMIT_B)]);
    let report = prune_previews(&api, &repo(), 1, &keep_tags, &NoPins, NOW).expect("prune");
    assert_eq!(
        report,
        format!(
            "deleted release {}\ndeleted tag {}\n",
            tag_of(COMMIT_A),
            tag_of(COMMIT_A)
        )
    );
    for survivor in [COMMIT_B, COMMIT_C, COMMIT_D, COMMIT_E] {
        assert!(api.state().refs.contains_key(&tag_of(survivor)));
    }
}
