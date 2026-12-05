// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use velnor_runner_github::workflow_run::{
    VerifiedJobWorkflowRef, VerifiedWorkflowSource, WorkflowRefKind, WorkflowRun,
};

use super::{branch_claim, root_workflow_path};
use crate::config::{
    ConnectionId, KeychainReference, RepositoryConnection, ScaleSetSelector, SourcePolicy,
    SourcePolicyMode, WorkflowEvent,
};
use crate::error::HostError;

const REPOSITORY: &str = "owner/repo";
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn run(path: &str, head_branch: &str) -> WorkflowRun {
    serde_json::from_value(json!({
        "id": 7,
        "event": "push",
        "path": path,
        "head_branch": head_branch,
        "head_sha": SHA,
        "workflow_id": 77,
        "run_attempt": 1,
        "referenced_workflows": [],
        "repository": {
            "id": 42,
            "name": "repo",
            "full_name": REPOSITORY,
            "owner": { "login": "owner" },
            "private": true
        }
    }))
    .unwrap_or_else(|error| unreachable!("{error}"))
}

fn root(path: &str, head_branch: &str, event_ref: &str) -> Result<String, HostError> {
    root_workflow_path(&run(path, head_branch), REPOSITORY, event_ref)
}

#[test]
fn an_at_sign_in_the_file_name_is_not_the_ref_separator() {
    assert_eq!(
        root(
            "owner/repo/.github/workflows/release@nightly.yml@refs/heads/main",
            "main",
            "refs/heads/main"
        )
        .as_deref(),
        Ok(".github/workflows/release@nightly.yml")
    );
    assert_eq!(
        root(
            ".github/workflows/release@nightly.yml",
            "main",
            "refs/heads/main"
        )
        .as_deref(),
        Ok(".github/workflows/release@nightly.yml")
    );
}

#[test]
fn only_the_revision_of_the_event_is_dropped_from_the_run_path() {
    for (path, head_branch, event_ref) in [
        (
            ".github/workflows/ci.yml@refs/heads/main",
            "main",
            "refs/heads/main",
        ),
        (".github/workflows/ci.yml@main", "main", "refs/heads/main"),
        (
            ".github/workflows/ci.yml@release@2",
            "release@2",
            "refs/heads/release@2",
        ),
        (
            "./.github/workflows/ci.yml@refs/heads/feature@2",
            "feature@2",
            "refs/heads/feature@2",
        ),
        (
            "owner/repo/.github/workflows/ci.yml@refs/tags/v1.yml@x",
            "v1.yml@x",
            "refs/tags/v1.yml@x",
        ),
        (".github/workflows/ci.yml", "main", "refs/heads/main"),
        (
            ".github/workflows/ci.yml@gh-readonly-queue/main/pr-1-abc",
            "gh-readonly-queue/main/pr-1-abc",
            "refs/merge-queue/x",
        ),
    ] {
        assert_eq!(
            root(path, head_branch, event_ref).as_deref(),
            Ok(".github/workflows/ci.yml"),
            "{path}"
        );
    }
    assert_eq!(
        root(
            ".github/workflows/ci.yaml@refs/heads/main",
            "main",
            "refs/heads/main"
        )
        .as_deref(),
        Ok(".github/workflows/ci.yaml")
    );
}

#[test]
fn a_run_path_whose_at_sign_is_not_followed_by_the_event_revision_stays_whole() {
    for name in [
        "approved.yml@x",
        "approved.yml@x.yml",
        "approved.yml@release.yml",
    ] {
        let path = format!(".github/workflows/{name}");
        assert_eq!(
            root(&path, "main", "refs/heads/main").as_deref(),
            Ok(path.as_str()),
            "{path}"
        );
        assert_eq!(
            root(
                &format!("{path}@refs/heads/main"),
                "main",
                "refs/heads/main"
            )
            .as_deref(),
            Ok(path.as_str()),
            "{path}@refs/heads/main"
        );
    }
}

fn connection() -> RepositoryConnection {
    RepositoryConnection::try_new(
        ConnectionId::parse("conn-test-1").unwrap_or_else(|e| unreachable!("{e:?}")),
        42,
        REPOSITORY.to_owned(),
        KeychainReference::parse("keychain:velnor.test/conn-test-1")
            .unwrap_or_else(|e| unreachable!("{e:?}")),
        ScaleSetSelector::try_new(
            "ubuntu-26.04-scale-set",
            &["velnor".to_owned(), "ubuntu-26.04-scale-set".to_owned()],
        )
        .unwrap_or_else(|e| unreachable!("{e:?}")),
        SourcePolicy::try_new(
            SourcePolicyMode::BranchRestricted,
            vec!["main".to_owned()],
            Vec::new(),
            vec![WorkflowEvent::Push],
            Vec::new(),
        )
        .unwrap_or_else(|e| unreachable!("{e:?}")),
    )
    .unwrap_or_else(|e| unreachable!("{e:?}"))
}

fn pushed_caller(file: &str) -> VerifiedWorkflowSource {
    let job_workflow_ref = format!("owner/repo/.github/workflows/{file}@refs/heads/main");
    VerifiedWorkflowSource {
        repository_id: 42,
        owner_name: "owner".to_owned(),
        repository_name: "repo".to_owned(),
        workflow_run_id: 7,
        event_name: "push".to_owned(),
        head_branch: Some("main".to_owned()),
        head_sha: SHA.to_owned(),
        job_workflow_ref: job_workflow_ref.clone(),
        job_workflow: VerifiedJobWorkflowRef {
            full_ref: job_workflow_ref,
            owner_name: "owner".to_owned(),
            repository_name: "repo".to_owned(),
            workflow_path: format!(".github/workflows/{file}"),
            reference: "refs/heads/main".to_owned(),
            kind: WorkflowRefKind::Branch,
        },
        workflow_source_sha: None,
        run_attempt: 1,
    }
}

#[test]
fn a_pushed_caller_named_with_a_trailing_revision_is_not_claimed_as_the_approved_workflow() {
    for file in [
        "approved.yml@x.yml",
        "approved.yml@x",
        "approved.yml@release.yml",
    ] {
        let claim = branch_claim(
            &connection(),
            &pushed_caller(file),
            &run(&format!(".github/workflows/{file}"), "main"),
        )
        .unwrap_or_else(|error| unreachable!("{error:?}"));
        assert_eq!(
            claim.workflow_ref,
            format!("owner/repo/.github/workflows/{file}@refs/heads/main"),
            "{file}"
        );
        assert_ne!(
            claim.workflow_ref,
            "owner/repo/.github/workflows/approved.yml@refs/heads/main"
        );
    }
}

#[test]
fn a_pushed_caller_on_the_main_branch_is_claimed_under_its_own_file_name() {
    let claim = branch_claim(
        &connection(),
        &pushed_caller("approved.yml"),
        &run(".github/workflows/approved.yml@refs/heads/main", "main"),
    )
    .unwrap_or_else(|error| unreachable!("{error:?}"));
    assert_eq!(
        claim.workflow_ref,
        "owner/repo/.github/workflows/approved.yml@refs/heads/main"
    );
}
