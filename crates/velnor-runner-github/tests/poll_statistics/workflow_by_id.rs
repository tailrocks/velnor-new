// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_runner_github::TransportFail;
use velnor_runner_github::workflow_run::{
    RepositoryTarget, RepositoryVisibility, RootWorkflowPath, VerifiedWorkflow, WorkflowRun,
    WorkflowRunError, get_workflow, get_workflow_run_attempt,
};

use super::common::Script;

pub(super) const TARGET: RepositoryTarget<'static> = RepositoryTarget {
    id: 7,
    owner: "owner",
    name: "repo",
    visibility: RepositoryVisibility::Private,
};
pub(super) const APPROVED: &str = ".github/workflows/approved.yml";
pub(super) const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub(super) const OTHER_SHA: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

pub(super) fn body(id: i64, path: &str) -> String {
    json!({"id": id, "node_id": "node", "name": "ci", "path": path, "state": "active"}).to_string()
}

pub(super) fn fetched(path: &str) -> VerifiedWorkflow {
    get_workflow(&mut Script::once(200, &body(7, path)), TARGET, 7, "token")
        .unwrap_or_else(|error| unreachable!("{path}: {error:?}"))
}

pub(super) fn run_body(path: &str, head_branch: Option<&str>, referenced: &Value) -> Value {
    json!({
        "id": 9001,
        "event": "push",
        "path": path,
        "head_branch": head_branch,
        "head_sha": SHA,
        "workflow_id": 7,
        "run_attempt": 1,
        "referenced_workflows": referenced,
        "repository": {
            "id": 7,
            "name": "repo",
            "full_name": "owner/repo",
            "owner": { "login": "owner" },
            "private": true
        }
    })
}

pub(super) fn run(path: &str, head_branch: Option<&str>) -> WorkflowRun {
    serde_json::from_value(run_body(path, head_branch, &json!([])))
        .unwrap_or_else(|error| unreachable!("{error}"))
}

fn root(
    api_path: &str,
    run_path: &str,
    head_branch: Option<&str>,
    known: &[&str],
) -> Option<RootWorkflowPath> {
    RootWorkflowPath::from_run(
        fetched(api_path),
        &run(run_path, head_branch),
        TARGET,
        known,
    )
}

#[test]
fn a_workflow_is_read_by_its_id_from_the_verified_repository_whatever_its_state() {
    let text = json!({"id": 7, "path": APPROVED, "state": "deleted"}).to_string();
    let mut script = Script::once(200, &text);
    let workflow =
        get_workflow(&mut script, TARGET, 7, "token").unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(script.seen.len(), 1);
    assert_eq!(script.seen[0].path, "/repos/owner/repo/actions/workflows/7");
    assert_eq!((workflow.id(), workflow.path()), (7, APPROVED));
}

#[test]
fn a_response_for_another_workflow_is_malformed() {
    let mut script = Script::once(200, &body(8, APPROVED));
    assert_eq!(
        get_workflow(&mut script, TARGET, 7, "token"),
        Err(WorkflowRunError::Malformed)
    );
}

#[test]
fn a_workflow_path_that_is_not_a_repository_workflow_file_is_malformed() {
    for path in [
        "",
        "ci.yml",
        "./.github/workflows/ci.yml",
        ".github/workflows/",
        ".github/workflows//ci.yml",
        ".github/workflows/../ci.yml",
        ".github/workflows/./ci.yml",
        ".github/workflows/ci.yml\n",
        "other/.github/workflows/ci.yml",
    ] {
        let mut script = Script::once(200, &body(7, path));
        assert_eq!(
            get_workflow(&mut script, TARGET, 7, "token"),
            Err(WorkflowRunError::Malformed),
            "{path:?}"
        );
    }
    let mut unreadable = Script::once(200, "not json");
    assert_eq!(
        get_workflow(&mut unreadable, TARGET, 7, "token"),
        Err(WorkflowRunError::Malformed)
    );
}

#[test]
fn an_api_failure_keeps_its_own_variant() {
    for (status, expected) in [
        (401, WorkflowRunError::HttpStatus(401)),
        (403, WorkflowRunError::HttpStatus(403)),
        (404, WorkflowRunError::HttpStatus(404)),
        (500, WorkflowRunError::Uncertain),
        (502, WorkflowRunError::Uncertain),
    ] {
        let mut script = Script::once(status, "{}");
        assert_eq!(
            get_workflow(&mut script, TARGET, 7, "token"),
            Err(expected),
            "{status}"
        );
    }
    for fail in [TransportFail::Timeout, TransportFail::Reset] {
        let mut script = Script::fail(fail);
        assert_eq!(
            get_workflow(&mut script, TARGET, 7, "token"),
            Err(WorkflowRunError::Uncertain)
        );
    }
    for status in [403, 404, 429, 500] {
        let workflow = get_workflow(&mut Script::once(status, "{}"), TARGET, 7, "token");
        let attempt = get_workflow_run_attempt(
            &mut Script::once(status, "{}"),
            "owner",
            "repo",
            7,
            1,
            "token",
        );
        assert_eq!(workflow.map(|_| ()), attempt.map(|_| ()), "{status}");
    }
}

#[test]
fn an_invalid_id_makes_no_request() {
    for id in [0, -1] {
        let mut script = Script::once(200, &body(7, APPROVED));
        assert_eq!(
            get_workflow(&mut script, TARGET, id, "token"),
            Err(WorkflowRunError::InvalidRequest)
        );
        assert_eq!(script.seen.len(), 0);
    }
}

#[test]
fn the_run_path_is_accepted_only_as_the_file_the_api_names() {
    let ci = ".github/workflows/ci.yml";
    for run_path in [
        ".github/workflows/ci.yml",
        "./.github/workflows/ci.yml",
        "owner/repo/.github/workflows/ci.yml",
        "./owner/repo/.github/workflows/ci.yml",
        ".github/workflows/ci.yml@main",
        ".github/workflows/ci.yml@refs/heads/main",
        "owner/repo/.github/workflows/ci.yml@refs/heads/main",
    ] {
        let accepted = root(ci, run_path, Some("main"), &[]);
        assert_eq!(
            accepted.as_ref().map(RootWorkflowPath::as_str),
            Some(ci),
            "{run_path}"
        );
    }
    let appended = root(ci, ".github/workflows/ci.yml@main", Some("main"), &[]);
    assert_eq!(
        appended
            .as_ref()
            .and_then(RootWorkflowPath::appended_revision),
        Some("main")
    );
    let exact = root(ci, ".github/workflows/ci.yml", Some("main"), &[]);
    assert_eq!(
        exact.as_ref().and_then(RootWorkflowPath::appended_revision),
        None
    );
}

#[test]
fn the_ambiguous_name_is_decided_by_the_api() {
    let run_path = ".github/workflows/approved.yml@release.yml";
    let whole = root(run_path, run_path, Some("release.yml"), &[]);
    assert_eq!(whole.as_ref().map(RootWorkflowPath::as_str), Some(run_path));
    assert_eq!(
        whole.as_ref().and_then(RootWorkflowPath::appended_revision),
        None
    );
    let trimmed = root(APPROVED, run_path, Some("release.yml"), &[]);
    assert_eq!(
        trimmed.as_ref().map(RootWorkflowPath::as_str),
        Some(APPROVED)
    );
    assert_eq!(
        trimmed
            .as_ref()
            .and_then(RootWorkflowPath::appended_revision),
        Some("release.yml")
    );
}

#[test]
fn a_run_path_that_only_ends_in_a_revision_like_name_is_refused() {
    for run_path in [
        ".github/workflows/approved.yml@x",
        ".github/workflows/approved.yml@x.yml",
        ".github/workflows/approved.yml@release.yml",
        ".github/workflows/other.yml",
        ".github/workflows/approved.yml@refs/heads/other",
    ] {
        assert!(root(APPROVED, run_path, Some("main"), &["refs/heads/main"]).is_none());
    }
}

#[test]
fn a_workflow_id_that_now_names_a_different_file_is_refused() {
    assert!(
        root(
            ".github/workflows/renamed.yml",
            ".github/workflows/approved.yml",
            Some("main"),
            &[]
        )
        .is_none()
    );
}

#[test]
fn the_comparison_is_exact_and_only_the_verified_repository_prefix_is_dropped_once() {
    for run_path in [
        ".github/workflows/CI.yml",
        ".GitHub/Workflows/ci.yml",
        "OWNER/REPO/.github/workflows/ci.yml",
        "other/repo/.github/workflows/ci.yml",
        "other/repo/.github/workflows/ci.yml@main",
        "owner/repo/owner/repo/.github/workflows/ci.yml",
    ] {
        assert!(
            root(".github/workflows/ci.yml", run_path, Some("main"), &[]).is_none(),
            "{run_path}"
        );
    }
}

#[test]
fn an_empty_known_revision_never_matches() {
    assert!(
        root(
            ".github/workflows/ci.yml",
            ".github/workflows/ci.yml@",
            None,
            &[""]
        )
        .is_none()
    );
}
