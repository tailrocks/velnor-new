// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_ci::error::CiError;
use velnor_ci::release_preview::{NoPins, TapPins, prune_previews};
use velnor_release::TapRepo;

use super::fake::{
    COMMIT_A, COMMIT_B, COMMIT_C, COMMIT_D, FakePreviewApi, FakeRef, FakeRelease,
    StateTriggeredPins, repo, tag_of,
};
use super::tap_fake::{FakeTapBlob, FakeTapGitHub, FakeTapPull, FakeTapState, FakeTapTree};

const NOW: i64 = 1_800_000_000;
const OLD: &str = "2026-12-01T00:00:00Z";
const NEWEST: &str = "2026-12-20T00:00:00Z";

fn check_recheck_tap_skip() {
    let api = FakePreviewApi::new("acme/widget", "main", COMMIT_B);
    api.add_published_preview(
        &tag_of(COMMIT_B),
        "0.1.0-preview.2+bbbbbbb",
        NEWEST,
        Some(NEWEST),
        COMMIT_B,
        &["a.tar.gz"],
    );
    api.add_published_preview(
        &tag_of(COMMIT_A),
        "0.1.0-preview.1+aaaaaaa",
        OLD,
        Some(OLD),
        COMMIT_A,
        &["a.tar.gz"],
    );
    let pins = StateTriggeredPins {
        api: &api,
        on_recheck: Ok(BTreeSet::from([tag_of(COMMIT_A)])),
        on_after_release_delete: None,
    };
    let report = prune_previews(&api, &repo(), 1, &BTreeSet::new(), &pins, NOW)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(report.contains(&format!(
        "skip tag {}: the tap references it",
        tag_of(COMMIT_A)
    )));
    assert_eq!(api.state().deletes, Vec::<String>::new());
    assert!(api.state().refs.contains_key(&tag_of(COMMIT_A)));
}

fn check_recheck_abort_and_race() {
    let abort_api = FakePreviewApi::new("acme/widget", "main", COMMIT_C);
    for (commit, tag, ver) in [
        (COMMIT_C, tag_of(COMMIT_C), "0.1.0-preview.3+ccccccc"),
        (COMMIT_B, tag_of(COMMIT_B), "0.1.0-preview.2+bbbbbbb"),
        (COMMIT_A, tag_of(COMMIT_A), "0.1.0-preview.1+aaaaaaa"),
    ] {
        let ts = if commit == COMMIT_C { NEWEST } else { OLD };
        abort_api.add_published_preview(&tag, ver, ts, Some(ts), commit, &["a.tar.gz"]);
    }
    let fail_pins = StateTriggeredPins {
        api: &abort_api,
        on_recheck: Ok(BTreeSet::new()),
        on_after_release_delete: Some(Err(CiError::new("tap vanished mid-prune"))),
    };
    assert!(prune_previews(&abort_api, &repo(), 1, &BTreeSet::new(), &fail_pins, NOW).is_err());
    assert_eq!(abort_api.state().deletes.len(), 1);
    assert!(abort_api.state().deletes[0].contains("/releases/"));

    let race_api = FakePreviewApi::new("acme/widget", "main", COMMIT_B);
    let newest_id = race_api.add_published_preview(
        &tag_of(COMMIT_B),
        "0.1.0-preview.2+bbbbbbb",
        NEWEST,
        Some(NEWEST),
        COMMIT_B,
        &["a.tar.gz"],
    );
    race_api.add_published_preview(
        &tag_of(COMMIT_A),
        "0.1.0-preview.1+aaaaaaa",
        OLD,
        Some(OLD),
        COMMIT_A,
        &["a.tar.gz"],
    );
    race_api.state().remove_on_recheck_id = Some(newest_id);
    let race_report = prune_previews(&race_api, &repo(), 1, &BTreeSet::new(), &NoPins, NOW)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(race_report.contains(&format!(
        "skip release {}: it is no longer expired",
        tag_of(COMMIT_A)
    )));
    assert_eq!(race_api.state().deletes, Vec::<String>::new());
}

fn check_recheck_tap_skip_after_release_delete() {
    let post_tap_api = FakePreviewApi::new("acme/widget", "main", COMMIT_B);
    post_tap_api.add_published_preview(
        &tag_of(COMMIT_B),
        "0.1.0-preview.2+bbbbbbb",
        NEWEST,
        Some(NEWEST),
        COMMIT_B,
        &["a.tar.gz"],
    );
    let rel_a_id = post_tap_api.add_published_preview(
        &tag_of(COMMIT_A),
        "0.1.0-preview.1+aaaaaaa",
        OLD,
        Some(OLD),
        COMMIT_A,
        &["a.tar.gz"],
    );
    let pins = StateTriggeredPins {
        api: &post_tap_api,
        on_recheck: Ok(BTreeSet::new()),
        on_after_release_delete: Some(Ok(BTreeSet::from([tag_of(COMMIT_A)]))),
    };
    let report = prune_previews(&post_tap_api, &repo(), 1, &BTreeSet::new(), &pins, NOW)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(report.contains(&format!("deleted release {}", tag_of(COMMIT_A))));
    assert!(report.contains(&format!(
        "skip tag {}: the tap references it",
        tag_of(COMMIT_A)
    )));
    assert_eq!(
        post_tap_api.state().deletes,
        vec![format!("/repos/acme/widget/releases/{rel_a_id}")]
    );
    assert!(post_tap_api.state().refs.contains_key(&tag_of(COMMIT_A)));
}

fn check_retagged_release_is_skipped() {
    let api = FakePreviewApi::new("acme/widget", "main", COMMIT_C);
    api.add_published_preview(
        &tag_of(COMMIT_C),
        "0.1.0-preview.3+ccccccc",
        NEWEST,
        Some(NEWEST),
        COMMIT_C,
        &["a.tar.gz"],
    );
    let rel_a_id = api.add_published_preview(
        &tag_of(COMMIT_A),
        "0.1.0-preview.1+aaaaaaa",
        OLD,
        Some(OLD),
        COMMIT_A,
        &["a.tar.gz"],
    );
    api.state().retag_on_recheck = Some((rel_a_id, tag_of(COMMIT_B)));
    let pins = StateTriggeredPins {
        api: &api,
        on_recheck: Ok(BTreeSet::from([tag_of(COMMIT_B)])),
        on_after_release_delete: None,
    };
    let report = prune_previews(&api, &repo(), 1, &BTreeSet::new(), &pins, NOW)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(report.contains(&format!(
        "skip release {}: it is no longer expired",
        tag_of(COMMIT_A)
    )));
    assert_eq!(api.state().deletes, Vec::<String>::new());
}

pub(super) fn run_prune_rechecks_pins_before_each_delete() {
    check_recheck_tap_skip();
    check_recheck_tap_skip_after_release_delete();
    check_recheck_abort_and_race();
    check_retagged_release_is_skipped();
    check_concurrent_release_blocks_tag_delete();
}

fn check_concurrent_release_blocks_tag_delete() {
    let post_api = FakePreviewApi::new("acme/widget", "main", COMMIT_B);
    post_api.add_published_preview(
        &tag_of(COMMIT_B),
        "0.1.0-preview.2+bbbbbbb",
        NEWEST,
        Some(NEWEST),
        COMMIT_B,
        &["a.tar.gz"],
    );
    post_api.add_published_preview(
        &tag_of(COMMIT_A),
        "0.1.0-preview.1+aaaaaaa",
        OLD,
        Some(OLD),
        COMMIT_A,
        &["a.tar.gz"],
    );
    post_api.state().inject_on_release_delete = Some(FakeRelease {
        id: 888,
        tag_name: tag_of(COMMIT_A),
        name: Some("0.1.0-preview.1+aaaaaaa".to_owned()),
        draft: true,
        prerelease: true,
        created_at: NEWEST.to_owned(),
        published_at: None,
        author_login: None,
        author_type: None,
        assets: Vec::new(),
    });
    let post_report = prune_previews(&post_api, &repo(), 1, &BTreeSet::new(), &NoPins, NOW)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(post_report.contains(&format!(
        "skip tag {}: release 888 still names it",
        tag_of(COMMIT_A)
    )));
    assert!(post_api.state().refs.contains_key(&tag_of(COMMIT_A)));

    let orphan_api = FakePreviewApi::new("acme/widget", "main", COMMIT_A);
    orphan_api
        .state()
        .refs
        .insert(tag_of(COMMIT_A), FakeRef::commit(COMMIT_A));
    orphan_api.state().inject_on_ref_lookup = Some(FakeRelease {
        id: 889,
        tag_name: tag_of(COMMIT_A),
        name: Some("0.1.0-preview.1+aaaaaaa".to_owned()),
        draft: true,
        prerelease: true,
        created_at: NEWEST.to_owned(),
        published_at: None,
        author_login: None,
        author_type: None,
        assets: Vec::new(),
    });
    let orphan_report = prune_previews(&orphan_api, &repo(), 1, &BTreeSet::new(), &NoPins, NOW)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(orphan_report.contains(&format!(
        "skip tag {}: release 889 still names it",
        tag_of(COMMIT_A)
    )));
    assert_eq!(orphan_api.state().deletes, Vec::<String>::new());
    assert!(orphan_api.state().refs.contains_key(&tag_of(COMMIT_A)));
}

fn download_url(tag: &str) -> String {
    format!("url \"https://github.com/acme/widget/releases/download/{tag}/a.tar.gz\"")
}

fn sibling_tap_state() -> FakeTapState {
    let main_sha = "1000000000000000000000000000000000000000";
    let pr_sha = "2000000000000000000000000000000000000000";
    let mut tap = FakeTapState::new("acme/homebrew-tap", "main", main_sha);
    tap.pulls.push(FakeTapPull {
        number: 12,
        head_sha: pr_sha.to_owned(),
    });
    let blobs = [
        ("a100000000000000000000000000000000000000", COMMIT_A),
        ("b200000000000000000000000000000000000000", COMMIT_B),
        ("a200000000000000000000000000000000000000", COMMIT_D),
        ("b100000000000000000000000000000000000000", COMMIT_C),
    ];
    for (sha, commit) in blobs {
        tap.blobs.insert(
            sha.to_owned(),
            FakeTapBlob::from_text(&download_url(&tag_of(commit)), 0),
        );
    }
    tap.trees.insert(
        main_sha.to_owned(),
        FakeTapTree {
            truncated: false,
            status: None,
            entries: vec![
                (
                    "Formula/alpha-preview.rb".to_owned(),
                    "100644".to_owned(),
                    "blob".to_owned(),
                    blobs[0].0.to_owned(),
                ),
                (
                    "Formula/beta-preview.rb".to_owned(),
                    "100644".to_owned(),
                    "blob".to_owned(),
                    blobs[1].0.to_owned(),
                ),
            ],
        },
    );
    tap.trees.insert(
        pr_sha.to_owned(),
        FakeTapTree {
            truncated: false,
            status: None,
            entries: vec![
                (
                    "Formula/alpha-preview.rb".to_owned(),
                    "100644".to_owned(),
                    "blob".to_owned(),
                    blobs[2].0.to_owned(),
                ),
                (
                    "Formula/beta-preview.rb".to_owned(),
                    "100644".to_owned(),
                    "blob".to_owned(),
                    blobs[3].0.to_owned(),
                ),
            ],
        },
    );
    tap
}

pub(super) fn run_prune_keeps_sibling_formula_pin() {
    let api = FakePreviewApi::new("acme/widget", "main", COMMIT_D);
    for (commit, ver, ts) in [
        (COMMIT_D, "0.1.0-preview.4+ddddddd", NEWEST),
        (COMMIT_B, "0.1.0-preview.2+bbbbbbb", OLD),
        (COMMIT_A, "0.1.0-preview.1+aaaaaaa", OLD),
        (COMMIT_C, "0.1.0-preview.3+ccccccc", OLD),
    ] {
        api.add_published_preview(&tag_of(commit), ver, ts, Some(ts), commit, &["a.tar.gz"]);
    }
    let tap_gh = FakeTapGitHub::new(sibling_tap_state());
    let tap_repo = TapRepo::parse("acme/homebrew-tap").unwrap_or_else(|| unreachable!("tap"));
    let pins = TapPins::new(&tap_gh, repo(), &tap_repo).unwrap_or_else(|e| unreachable!("{e}"));
    let report = prune_previews(&api, &repo(), 1, &BTreeSet::new(), &pins, NOW)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        report.lines().filter(|l| l.starts_with("deleted ")).count(),
        0
    );
    for commit in [COMMIT_A, COMMIT_B, COMMIT_C, COMMIT_D] {
        assert!(api.state().refs.contains_key(&tag_of(commit)));
    }
}
