// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_ci::release_preview::{PinSource, TapPins, prune_previews};
use velnor_release::TapRepo;

use super::fake::{COMMIT_A, COMMIT_B, COMMIT_C, COMMIT_D, FakePreviewApi, repo, tag_of};
use super::tap_fake::{FakeTapBlob, FakeTapGitHub, FakeTapPull, FakeTapState, FakeTapTree};

const NOW: i64 = 1_800_000_000;

fn tap_repo() -> TapRepo {
    TapRepo::parse("acme/homebrew-tap").unwrap_or_else(|| unreachable!("tap"))
}

fn download_url(source: &str, tag: &str) -> String {
    format!("url \"https://github.com/{source}/releases/download/{tag}/a.tar.gz\"")
}

#[test]
fn tap_pins_reads_all_formulas_mixed_case_wrapped_blobs_and_encoded_branch() {
    let main_sha = "1000000000000000000000000000000000000000";
    let fork_pr_sha = "2000000000000000000000000000000000000000";
    let mut tap = FakeTapState::new("acme/homebrew-tap", "release/#&x", main_sha);
    tap.pulls.push(FakeTapPull {
        number: 77,
        head_sha: fork_pr_sha.to_owned(),
    });
    let blob_a = "a100000000000000000000000000000000000000";
    let blob_other = "a200000000000000000000000000000000000000";
    let blob_pr = "a300000000000000000000000000000000000000";
    let main_text = format!(
        "{}\n{}",
        download_url("Acme/Widget", &tag_of(COMMIT_A)),
        download_url("acme/widget", "v1.0.0")
    );
    tap.blobs
        .insert(blob_a.to_owned(), FakeTapBlob::from_text(&main_text, 76));
    tap.blobs.insert(
        blob_other.to_owned(),
        FakeTapBlob::from_text(&download_url("other/tool", &tag_of(COMMIT_B)), 76),
    );
    tap.blobs.insert(
        blob_pr.to_owned(),
        FakeTapBlob::from_text(&download_url("acme/widget", &tag_of(COMMIT_C)), 76),
    );
    tap.trees.insert(
        main_sha.to_owned(),
        FakeTapTree {
            truncated: false,
            status: None,
            entries: vec![
                (
                    "Formula/widget-preview.rb".to_owned(),
                    "100644".to_owned(),
                    "blob".to_owned(),
                    blob_a.to_owned(),
                ),
                (
                    "Formula/other.rb".to_owned(),
                    "100755".to_owned(),
                    "blob".to_owned(),
                    blob_other.to_owned(),
                ),
                (
                    ".velnor/homebrew.toml".to_owned(),
                    "100644".to_owned(),
                    "blob".to_owned(),
                    blob_other.to_owned(),
                ),
            ],
        },
    );
    tap.trees.insert(
        fork_pr_sha.to_owned(),
        FakeTapTree {
            truncated: false,
            status: None,
            entries: vec![(
                "Formula/custom.rb".to_owned(),
                "100644".to_owned(),
                "blob".to_owned(),
                blob_pr.to_owned(),
            )],
        },
    );
    let tap_gh = FakeTapGitHub::new(tap);
    let pins = TapPins::new(&tap_gh, repo(), &tap_repo()).expect("tap pins");
    assert_eq!(
        pins.pins().expect("pins"),
        BTreeSet::from([tag_of(COMMIT_A), tag_of(COMMIT_C)])
    );
    assert!(
        tap_gh
            .state()
            .requests
            .iter()
            .any(|path| path == "/repos/acme/homebrew-tap/branches/release%2F%23%26x")
    );
}

#[test]
fn tap_pins_retries_shifting_open_pulls() {
    let main_sha = "1000000000000000000000000000000000000000";
    let pr101_sha = "2000000000000000000000000000000000000000";
    let mut tap = FakeTapState::new("acme/homebrew-tap", "main", main_sha);
    for num in 1..=101u64 {
        let head = if num == 101 { pr101_sha } else { main_sha };
        tap.pulls.push(FakeTapPull {
            number: num,
            head_sha: head.to_owned(),
        });
    }
    tap.shift_after_first_page2 = Some(
        tap.pulls
            .iter()
            .filter(|pull| pull.number != 50)
            .cloned()
            .collect(),
    );
    let blob_main = "a100000000000000000000000000000000000000";
    let blob_101 = "a200000000000000000000000000000000000000";
    tap.blobs
        .insert(blob_main.to_owned(), FakeTapBlob::from_text("", 0));
    tap.blobs.insert(
        blob_101.to_owned(),
        FakeTapBlob::from_text(&download_url("acme/widget", &tag_of(COMMIT_D)), 0),
    );
    tap.trees.insert(
        main_sha.to_owned(),
        FakeTapTree {
            truncated: false,
            status: None,
            entries: vec![(
                "Formula/x.rb".to_owned(),
                "100644".to_owned(),
                "blob".to_owned(),
                blob_main.to_owned(),
            )],
        },
    );
    tap.trees.insert(
        pr101_sha.to_owned(),
        FakeTapTree {
            truncated: false,
            status: None,
            entries: vec![(
                "Formula/y.rb".to_owned(),
                "100644".to_owned(),
                "blob".to_owned(),
                blob_101.to_owned(),
            )],
        },
    );
    let tap_gh = FakeTapGitHub::new(tap);
    let pins = TapPins::new(&tap_gh, repo(), &tap_repo()).expect("tap pins");
    assert!(
        pins.pins()
            .expect("stabilized pins")
            .contains(&tag_of(COMMIT_D))
    );
}

#[test]
fn tap_pins_aborts_when_open_pulls_never_stabilize() {
    let main_sha = "1000000000000000000000000000000000000000";
    let mut unstable = FakeTapState::new("acme/homebrew-tap", "main", main_sha);
    unstable.pulls.push(FakeTapPull {
        number: 1,
        head_sha: main_sha.to_owned(),
    });
    unstable.always_shift_pulls = true;
    let unstable_gh = FakeTapGitHub::new(unstable);
    let unstable_pins = TapPins::new(&unstable_gh, repo(), &tap_repo()).expect("unstable");
    let api = FakePreviewApi::new("acme/widget", "main", COMMIT_B);
    api.add_published_preview(
        &tag_of(COMMIT_B),
        "0.1.0-preview.2+bbbbbbb",
        "2026-12-12T00:00:00Z",
        Some("2026-12-12T00:00:00Z"),
        COMMIT_B,
        &["a.tar.gz"],
    );
    api.add_published_preview(
        &tag_of(COMMIT_A),
        "0.1.0-preview.1+aaaaaaa",
        "2026-12-01T00:00:00Z",
        Some("2026-12-01T00:00:00Z"),
        COMMIT_A,
        &["a.tar.gz"],
    );
    let err = prune_previews(&api, &repo(), 1, &BTreeSet::new(), &unstable_pins, NOW)
        .expect_err("unstable fails");
    assert!(err.to_string().contains("changed while they were listed"));
    assert_eq!(api.state().deletes, Vec::<String>::new());
}

fn run_tap_error_case<F: FnOnce(&mut FakeTapState)>(
    main_sha: &str,
    blob_sha: &str,
    configure: F,
) -> String {
    let api = FakePreviewApi::new("acme/widget", "main", COMMIT_B);
    api.add_published_preview(
        &tag_of(COMMIT_B),
        "0.1.0-preview.2+bbbbbbb",
        "2026-12-12T00:00:00Z",
        Some("2026-12-12T00:00:00Z"),
        COMMIT_B,
        &["a.tar.gz"],
    );
    api.add_published_preview(
        &tag_of(COMMIT_A),
        "0.1.0-preview.1+aaaaaaa",
        "2026-12-01T00:00:00Z",
        Some("2026-12-01T00:00:00Z"),
        COMMIT_A,
        &["a.tar.gz"],
    );
    let mut tap = FakeTapState::new("acme/homebrew-tap", "main", main_sha);
    tap.trees.insert(
        main_sha.to_owned(),
        FakeTapTree {
            truncated: false,
            status: None,
            entries: vec![(
                "Formula/w.rb".to_owned(),
                "100644".to_owned(),
                "blob".to_owned(),
                blob_sha.to_owned(),
            )],
        },
    );
    tap.blobs
        .insert(blob_sha.to_owned(), FakeTapBlob::from_text("ok", 0));
    configure(&mut tap);
    let tap_gh = FakeTapGitHub::new(tap);
    let pins = TapPins::new(&tap_gh, repo(), &tap_repo()).unwrap_or_else(|e| unreachable!("{e}"));
    let err = prune_previews(&api, &repo(), 1, &BTreeSet::new(), &pins, NOW)
        .err()
        .unwrap_or_else(|| unreachable!("must fail"));
    assert_eq!(api.state().deletes, Vec::<String>::new());
    err.to_string()
}

#[test]
fn tap_pins_fails_closed_on_repository_tree_and_blob_errors() {
    let main_sha = "1000000000000000000000000000000000000000";
    let blob_sha = "b100000000000000000000000000000000000000";
    assert!(
        run_tap_error_case(main_sha, blob_sha, |s| s.repo_status = Some(404))
            .contains("cannot be read with this token")
    );
    assert!(
        run_tap_error_case(main_sha, blob_sha, |s| {
            if let Some(t) = s.trees.get_mut(main_sha) {
                t.truncated = true;
            }
        })
        .contains("cannot be read completely")
    );
    assert!(
        run_tap_error_case(main_sha, blob_sha, |s| {
            s.trees.clear();
        })
        .contains("cannot be read completely")
    );
    assert!(
        run_tap_error_case(main_sha, blob_sha, |s| {
            if let Some(t) = s.trees.get_mut(main_sha) {
                t.status = Some(500);
            }
        })
        .contains("cannot be read completely")
    );
    assert!(
        run_tap_error_case(main_sha, blob_sha, |s| {
            s.blobs.clear();
        })
        .contains("cannot be read completely")
    );
    assert!(
        run_tap_error_case(main_sha, blob_sha, |s| {
            if let Some(b) = s.blobs.get_mut(blob_sha) {
                b.size = (1 << 20) + 1;
            }
        })
        .contains("cannot be read completely")
    );
}
