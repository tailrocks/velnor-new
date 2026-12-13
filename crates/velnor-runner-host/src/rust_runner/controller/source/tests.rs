// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{LaunchGrant, grant_for_tests};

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
