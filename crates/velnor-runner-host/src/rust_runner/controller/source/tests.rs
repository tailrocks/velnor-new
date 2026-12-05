// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{LaunchGrant, grant_for_tests, root_workflow_path};

const REPOSITORY: &str = "owner/repo";

#[test]
fn an_at_sign_in_the_file_name_is_not_the_ref_separator() {
    assert_eq!(
        root_workflow_path(
            "owner/repo/.github/workflows/release@nightly.yml@refs/heads/main",
            REPOSITORY
        )
        .as_deref(),
        Ok(".github/workflows/release@nightly.yml")
    );
    assert_eq!(
        root_workflow_path(".github/workflows/release@nightly.yml", REPOSITORY).as_deref(),
        Ok(".github/workflows/release@nightly.yml")
    );
}

#[test]
fn the_ref_is_dropped_whatever_it_contains() {
    for path in [
        ".github/workflows/ci.yml@refs/heads/main",
        ".github/workflows/ci.yml@main",
        ".github/workflows/ci.yml@release@2",
        "./.github/workflows/ci.yml@refs/heads/feature@2",
        "owner/repo/.github/workflows/ci.yml@refs/tags/v1.yml@x",
        ".github/workflows/ci.yml",
    ] {
        assert_eq!(
            root_workflow_path(path, REPOSITORY).as_deref(),
            Ok(".github/workflows/ci.yml"),
            "{path}"
        );
    }
    assert_eq!(
        root_workflow_path(".github/workflows/ci.yaml@refs/heads/main", REPOSITORY).as_deref(),
        Ok(".github/workflows/ci.yaml")
    );
}

#[test]
fn the_file_name_ends_at_the_last_at_sign_before_the_first_slash_of_the_ref() {
    for (path, expected) in [
        (
            "owner/repo/.github/workflows/a.yml@refs/heads/x.yaml@y",
            ".github/workflows/a.yml",
        ),
        (
            ".github/workflows/a.yaml@b.yml@refs/heads/x.yml@y",
            ".github/workflows/a.yaml@b.yml",
        ),
        (
            ".github/workflows/a@b.yml@refs/tags/v1.yml@x",
            ".github/workflows/a@b.yml",
        ),
    ] {
        assert_eq!(
            root_workflow_path(path, REPOSITORY).as_deref(),
            Ok(expected),
            "{path}"
        );
    }
}

fn grant(event: &str, event_ref: &str, head_repository_id: Option<i64>) -> LaunchGrant {
    grant_for_tests(event, event_ref, head_repository_id)
}

fn facts(grant: &LaunchGrant) -> Option<serde_json::Value> {
    let facts = grant.trusted_facts()?;
    serde_json::from_slice(&facts.to_file()).ok()
}

#[test]
fn a_push_a_tag_and_a_merge_queue_run_each_give_the_facts_of_their_own_event() {
    let branch = facts(&grant("push", "refs/heads/main", None)).unwrap_or_default();
    assert_eq!(
        branch["event"],
        serde_json::json!({"kind": "branch", "branch": "main"})
    );
    assert_eq!(branch["repository_id"], 42);
    assert_eq!(branch["run_attempt"], 2);
    assert_eq!(branch["event_name"], "push");
    assert_eq!(branch["sha"], "0123456789abcdef0123456789abcdef01234567");
    let tag = facts(&grant("push", "refs/tags/v1", None)).unwrap_or_default();
    assert_eq!(
        tag["event"],
        serde_json::json!({"kind": "tag", "name": "v1"})
    );
    let queue = facts(&grant(
        "merge_group",
        "refs/heads/gh-readonly-queue/main/pr-1-abc",
        None,
    ))
    .unwrap_or_default();
    assert_eq!(
        queue["event"],
        serde_json::json!({"kind": "merge_group", "queue_branch": "gh-readonly-queue/main/pr-1-abc"})
    );
}

#[test]
fn an_event_ref_that_names_neither_a_branch_nor_a_tag_gives_no_facts() {
    for (event, reference) in [
        ("push", "refs/notes/x"),
        ("push", "main"),
        ("merge_group", "refs/merge-queue/x"),
        ("pull_request", "refs/pull/7/merge"),
    ] {
        assert!(
            facts(&grant(event, reference, None)).is_none(),
            "{event} {reference}"
        );
    }
}

#[test]
fn a_pull_request_from_the_repository_itself_gives_facts_with_a_same_repository_head() {
    let facts = facts(&grant("pull_request", "refs/pull/7/merge", Some(42)));
    assert_eq!(
        facts.map(|facts| facts["event"].clone()),
        Some(serde_json::json!({
            "kind": "pull_request",
            "number": 7,
            "base_branch": "main",
            "head": "same_repository"
        }))
    );
}

#[test]
fn a_pull_request_whose_head_is_in_another_repository_gives_no_facts() {
    for head in [43, 0, -1, i64::MAX] {
        assert!(
            facts(&grant("pull_request", "refs/pull/7/merge", Some(head))).is_none(),
            "head repository {head}"
        );
    }
}
