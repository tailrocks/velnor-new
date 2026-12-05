// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use velnor_runner_github::workflow_run::{
    ComparedHookSourceFacts, HookSourceError, RepositoryTarget, UntrustedHookSourceInput,
    compare_hook_source,
};

use super::common::{Script, exchange};

const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DEPLOY_SHA: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const DEPLOY: &str = "owner/repo/.github/workflows/deploy.yml@refs/heads/main";

fn input_bytes(event_name: &str, event_ref: &str) -> Vec<u8> {
    input_for(event_name, event_ref, "ci.yml", DEPLOY)
}

fn input_for(event_name: &str, event_ref: &str, file: &str, job_workflow_ref: &str) -> Vec<u8> {
    json!({
        "repository_id": 7_i64,
        "repository": "owner/repo",
        "run_id": 9001_i64,
        "run_attempt": 1_i64,
        "event_name": event_name,
        "event_ref": event_ref,
        "workflow_ref": format!("owner/repo/.github/workflows/{file}@{event_ref}"),
        "workflow_sha": SHA,
        "tested_sha": SHA,
        "job_workflow_ref": job_workflow_ref
    })
    .to_string()
    .into_bytes()
}

fn compare(
    event_name: &str,
    event_ref: &str,
    head_branch: Option<&str>,
) -> Result<ComparedHookSourceFacts, HookSourceError> {
    compare_with(
        &input_bytes(event_name, event_ref),
        event_name,
        ".github/workflows/ci.yml",
        "owner/repo/.github/workflows/deploy.yml",
        head_branch,
    )
}

fn compare_with(
    bytes: &[u8],
    event_name: &str,
    run_path: &str,
    referenced_path: &str,
    head_branch: Option<&str>,
) -> Result<ComparedHookSourceFacts, HookSourceError> {
    compare_referencing(
        bytes,
        event_name,
        run_path,
        (referenced_path, "refs/heads/main"),
        head_branch,
    )
}

fn compare_referencing(
    bytes: &[u8],
    event_name: &str,
    run_path: &str,
    (referenced_path, referenced_ref): (&str, &str),
    head_branch: Option<&str>,
) -> Result<ComparedHookSourceFacts, HookSourceError> {
    let input = UntrustedHookSourceInput::decode(bytes)?;
    let run_body = json!({
        "id": 9001,
        "event": event_name,
        "path": run_path,
        "head_branch": head_branch,
        "head_sha": SHA,
        "workflow_id": 77,
        "run_attempt": 1,
        "referenced_workflows": [
            {
                "path": referenced_path,
                "sha": DEPLOY_SHA,
                "ref": referenced_ref
            }
        ],
        "repository": {
            "id": 7,
            "name": "repo",
            "full_name": "owner/repo",
            "owner": { "login": "owner" },
            "private": true
        }
    })
    .to_string();
    let commit_body =
        json!({"sha": SHA, "message": "c", "tree": {"sha": "2".repeat(40)}, "parents": []})
            .to_string();
    let mut script = Script::replies(vec![
        Ok(exchange(200, &run_body)),
        Ok(exchange(200, &commit_body)),
        Ok(exchange(200, &commit_body)),
    ]);
    let target = RepositoryTarget {
        id: 7,
        owner: "owner",
        name: "repo",
        visibility: velnor_runner_github::workflow_run::RepositoryVisibility::Private,
    };
    compare_hook_source(&mut script, &input, target, "token-1")
}

#[test]
fn event_ref_that_is_not_the_run_branch_is_refused() {
    for (event_name, event_ref, head_branch) in [
        ("workflow_dispatch", "refs/heads/main", Some("feature")),
        ("push", "refs/heads/main", Some("feature")),
        ("schedule", "refs/heads/main", Some("feature")),
        ("workflow_dispatch", "refs/heads/main", None),
        ("workflow_dispatch", "refs/heads/Feature", Some("feature")),
        (
            "merge_group",
            "refs/heads/main",
            Some("gh-readonly-queue/main/pr-1-abc"),
        ),
        ("release", "refs/tags/v1", Some("v2")),
        ("release", "refs/tags/v1", None),
        ("push", "refs/tags/v1", Some("refs/tags/v1")),
    ] {
        assert_eq!(
            compare(event_name, event_ref, head_branch),
            Err(HookSourceError::Mismatch),
            "{event_name} {event_ref} {head_branch:?}"
        );
    }
}

#[test]
fn event_ref_that_is_the_run_branch_or_tag_is_accepted() {
    for (event_name, event_ref, head_branch) in [
        ("workflow_dispatch", "refs/heads/feature", "feature"),
        ("push", "refs/heads/team/feature", "team/feature"),
        (
            "merge_group",
            "refs/heads/gh-readonly-queue/main/pr-1-abc",
            "gh-readonly-queue/main/pr-1-abc",
        ),
        ("release", "refs/tags/v1", "v1"),
    ] {
        let facts = compare(event_name, event_ref, Some(head_branch))
            .unwrap_or_else(|error| panic!("{event_name} {event_ref}: {error:?}"));
        assert_eq!(facts.event_source(), (event_name, event_ref, SHA));
    }
}

#[test]
fn pull_ref_on_a_non_pull_request_event_never_reaches_the_comparison() {
    for event_name in ["push", "workflow_dispatch", "schedule", "merge_group"] {
        assert_eq!(
            UntrustedHookSourceInput::decode(&input_bytes(event_name, "refs/pull/7/merge")),
            Err(HookSourceError::InvalidInput),
            "{event_name}"
        );
    }
}

#[test]
fn a_root_workflow_file_name_with_an_at_sign_is_accepted_when_the_job_is_the_root() {
    let job = "owner/repo/.github/workflows/ci@2.yml@refs/heads/main";
    let bytes = input_for("push", "refs/heads/main", "ci@2.yml", job);
    let facts = compare_with(
        &bytes,
        "push",
        ".github/workflows/ci@2.yml@refs/heads/main",
        "owner/repo/.github/workflows/deploy.yml",
        Some("main"),
    )
    .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(facts.event_source(), ("push", "refs/heads/main", SHA));
}

#[test]
fn a_job_workflow_file_name_with_an_at_sign_is_matched_to_the_run() {
    let job = "owner/repo/.github/workflows/deploy@2.yml@refs/heads/main";
    let bytes = input_for("push", "refs/heads/main", "ci.yml", job);
    let facts = compare_with(
        &bytes,
        "push",
        ".github/workflows/ci.yml",
        "owner/repo/.github/workflows/deploy@2.yml@refs/heads/main",
        Some("main"),
    )
    .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(facts.job_workflow().0, job);
}

const RELEASE_ROOT: &str = "owner/repo/.github/workflows/ci.yml@refs/heads/release@2";
const RELEASE_DEPLOY: &str = "owner/repo/.github/workflows/deploy.yml@refs/heads/release@2";

#[test]
fn a_root_job_on_a_branch_whose_name_contains_an_at_sign_is_matched_to_the_unqualified_run_path() {
    let bytes = input_for("push", "refs/heads/release@2", "ci.yml", RELEASE_ROOT);
    let facts = compare_with(
        &bytes,
        "push",
        ".github/workflows/ci.yml@release@2",
        "owner/repo/.github/workflows/deploy.yml",
        Some("release@2"),
    )
    .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(facts.job_workflow(), (RELEASE_ROOT, None));
    let other_revision = compare_with(
        &bytes,
        "push",
        ".github/workflows/ci.yml@release@3",
        "owner/repo/.github/workflows/deploy.yml",
        Some("release@2"),
    );
    assert_eq!(other_revision, Err(HookSourceError::Mismatch));
}

#[test]
fn a_reusable_workflow_on_a_branch_whose_name_contains_an_at_sign_is_matched_to_the_run() {
    let bytes = input_for("push", "refs/heads/release@2", "ci.yml", RELEASE_DEPLOY);
    let facts = compare_referencing(
        &bytes,
        "push",
        ".github/workflows/ci.yml@refs/heads/release@2",
        (
            "owner/repo/.github/workflows/deploy.yml@release@2",
            "refs/heads/release@2",
        ),
        Some("release@2"),
    )
    .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(facts.job_workflow(), (RELEASE_DEPLOY, Some(DEPLOY_SHA)));
    let other_revision = compare_referencing(
        &bytes,
        "push",
        ".github/workflows/ci.yml@refs/heads/release@2",
        (
            "owner/repo/.github/workflows/deploy.yml@release@3",
            "refs/heads/release@3",
        ),
        Some("release@2"),
    );
    assert_eq!(other_revision, Err(HookSourceError::Mismatch));
}

#[test]
fn a_run_path_that_only_ends_in_a_revision_like_name_is_not_the_approved_root() {
    let root = "owner/repo/.github/workflows/approved.yml@refs/heads/main";
    for file in [
        "approved.yml@x",
        "approved.yml@x.yml",
        "approved.yml@release.yml",
    ] {
        let bytes = input_for("push", "refs/heads/main", "approved.yml", root);
        let result = compare_with(
            &bytes,
            "push",
            &format!(".github/workflows/{file}"),
            "owner/repo/.github/workflows/deploy.yml",
            Some("main"),
        );
        assert_eq!(result, Err(HookSourceError::Mismatch), "{file}");
    }
    let bytes = input_for("push", "refs/heads/main", "approved.yml", root);
    let accepted = compare_with(
        &bytes,
        "push",
        ".github/workflows/approved.yml@main",
        "owner/repo/.github/workflows/deploy.yml",
        Some("main"),
    );
    assert!(accepted.is_ok(), "{accepted:?}");
}

#[test]
fn a_reusable_workflow_whose_file_name_ends_in_a_revision_like_name_is_matched_whole() {
    let job = "owner/repo/.github/workflows/deploy.yml@x.yml@refs/heads/main";
    let bytes = input_for("push", "refs/heads/main", "ci.yml", job);
    let facts = compare_referencing(
        &bytes,
        "push",
        ".github/workflows/ci.yml@refs/heads/main",
        (
            "owner/repo/.github/workflows/deploy.yml@x.yml",
            "refs/heads/main",
        ),
        Some("main"),
    )
    .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(facts.job_workflow(), (job, Some(DEPLOY_SHA)));
    let approved = "owner/repo/.github/workflows/deploy.yml@refs/heads/main";
    let bytes = input_for("push", "refs/heads/main", "ci.yml", approved);
    let result = compare_referencing(
        &bytes,
        "push",
        ".github/workflows/ci.yml@refs/heads/main",
        (
            "owner/repo/.github/workflows/deploy.yml@x.yml",
            "refs/heads/main",
        ),
        Some("main"),
    );
    assert_eq!(result, Err(HookSourceError::Mismatch));
}
