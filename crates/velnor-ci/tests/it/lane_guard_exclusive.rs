// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::io::Repo;
use crate::lane_guard::{Case, HOST, fixture, guard, guard_with, listing, lists, text};

const PLAIN: &[Case] = &[
    ("tests::shared", false, true),
    ("tests::plain", false, true),
    ("tests::slow", true, true),
];
const LANE_RUN: &[Case] = &[("tests::shared", false, true)];

fn exclusive_repo(name: &str, lane_run: &[Case]) -> Repo {
    let repo = fixture(name);
    lists(
        &repo,
        &listing(&[(HOST, "listed", PLAIN)]),
        &listing(&[(HOST, "listed", lane_run)]),
        &listing(&[(HOST, "listed", lane_run)]),
    );
    repo.write_unstaged("o.json", &listing(&[(HOST, "listed", PLAIN)]));
    repo
}

#[test]
fn an_exclusive_lane_fails_for_a_default_only_test_that_matches_its_filter() {
    let repo = exclusive_repo("lane-guard-exclusive-fails", LANE_RUN);
    let output = guard_with(
        &repo,
        &["--features", "local-mode", "--exclusive"],
        "test(~tests::)",
        &[],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let expected = format!(
        "velnor-ci lane-guard: 1 test in the default build matches the exclusive lane filter but is not selected with features 'local-mode', so no job runs it
  filter: test(~tests::)
  run by no job: {HOST} tests::plain
narrow the filter of the [[test_lane]] in .velnor/rust-ci.toml so it leaves it to the default test steps, or drop exclusive, then run velnor-gen generate
"
    );
    assert!(text(&output.stderr).ends_with(&expected), "{output:?}");
}

#[test]
fn an_exclusive_lane_passes_when_the_lane_lists_every_default_test_it_owns() {
    let both: &[Case] = &[
        ("tests::shared", false, true),
        ("tests::plain", false, true),
    ];
    let repo = exclusive_repo("lane-guard-exclusive-passes", both);
    let output = guard_with(
        &repo,
        &["--features", "local-mode", "--exclusive"],
        "test(~tests::)",
        &[],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn a_rerun_lane_ignores_default_only_tests() {
    let repo = exclusive_repo("lane-guard-rerun", LANE_RUN);
    let output = guard(&repo, "local-mode", "test(~tests::)", &[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn an_exclusive_lane_lists_the_default_build_with_the_workspace_features() {
    let both: &[Case] = &[
        ("tests::shared", false, true),
        ("tests::plain", false, true),
    ];
    let with_w: &[Case] = &[
        ("tests::shared", false, true),
        ("tests::plain", false, true),
        ("tests::w_only", false, true),
    ];
    let repo = exclusive_repo("lane-guard-exclusive-workspace", both);
    repo.write_unstaged("w.json", &listing(&[(HOST, "listed", with_w)]));
    let flags = ["--features", "local-mode", "--exclusive"];
    let plain = guard_with(&repo, &flags, "test(~tests::)", &[]);
    assert_eq!(plain.status.code(), Some(0), "{plain:?}");
    let output = guard_with(
        &repo,
        &[&flags[..], &["--workspace-features", "w"]].concat(),
        "test(~tests::)",
        &[],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let expected = format!(
        "  run by no job: {HOST} tests::w_only
narrow the filter of the [[test_lane]] in .velnor/rust-ci.toml so it leaves it to the default test steps, or drop exclusive, then run velnor-gen generate
"
    );
    assert!(text(&output.stderr).ends_with(&expected), "{output:?}");
}

#[test]
fn the_default_listing_carries_the_workspace_features() {
    let lane: &[Case] = &[("tests::shared", false, true)];
    let universe: &[Case] = &[
        ("tests::shared", false, true),
        ("tests::w_only", false, true),
    ];
    let repo = fixture("lane-guard-default-workspace-features");
    lists(
        &repo,
        &listing(&[(HOST, "listed", lane)]),
        &listing(&[(HOST, "listed", universe)]),
        &listing(&[(HOST, "listed", lane)]),
    );
    repo.write_unstaged("o.json", &listing(&[(HOST, "listed", lane)]));
    repo.write_unstaged("w.json", &listing(&[(HOST, "listed", lane)]));
    repo.write_unstaged("dw.json", &listing(&[(HOST, "listed", universe)]));
    let output = guard_with(
        &repo,
        &[
            "--features",
            "local-mode",
            "--exclusive",
            "--workspace-features",
            "w",
        ],
        "test(~tests::shared)",
        &[],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}
