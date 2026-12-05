// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use velnor_runner_github::workflow_run::{
    RootWorkflowPath, VerifiedJobWorkflowRef, VerifiedWorkflowSource, WorkflowRefKind, WorkflowRun,
    get_workflow,
};
use velnor_runner_github::{Exchange, SessionRequest, Transport, TransportFail};

use super::branch_claim;
use crate::config::{
    ConnectionId, KeychainReference, RepositoryConnection, ScaleSetSelector, SourcePolicy,
    SourcePolicyMode, WorkflowEvent,
};

const REPOSITORY: &str = "owner/repo";
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

struct Reply(String);

impl Transport for Reply {
    fn exchange(&mut self, _request: &SessionRequest) -> Result<Exchange, TransportFail> {
        Ok(Exchange {
            status: 200,
            body: self.0.clone().into_bytes(),
        })
    }
}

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

fn root(run: &WorkflowRun, api_path: &str, event_ref: &str) -> Option<RootWorkflowPath> {
    let connection = connection();
    let target = connection
        .repository_target()
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    let reply = json!({"id": 77, "path": api_path}).to_string();
    let workflow = get_workflow(&mut Reply(reply), target, 77, "token")
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    RootWorkflowPath::from_run(workflow, run, target, &[event_ref])
}

fn pushed_caller(file: &str, reference: &str) -> VerifiedWorkflowSource {
    let job_workflow_ref = format!("owner/repo/.github/workflows/{file}@{reference}");
    VerifiedWorkflowSource {
        repository_id: 42,
        owner_name: "owner".to_owned(),
        repository_name: "repo".to_owned(),
        workflow_run_id: 7,
        event_name: "push".to_owned(),
        head_branch: reference.strip_prefix("refs/heads/").map(str::to_owned),
        head_sha: SHA.to_owned(),
        job_workflow_ref: job_workflow_ref.clone(),
        job_workflow: VerifiedJobWorkflowRef {
            full_ref: job_workflow_ref,
            owner_name: "owner".to_owned(),
            repository_name: "repo".to_owned(),
            workflow_path: format!(".github/workflows/{file}"),
            reference: reference.to_owned(),
            kind: WorkflowRefKind::Branch,
        },
        workflow_source_sha: None,
        run_attempt: 1,
    }
}

fn claimed(file: &str, run: &WorkflowRun, api_path: &str, event_ref: &str) -> String {
    let root = root(run, api_path, event_ref).unwrap_or_else(|| unreachable!("{api_path}"));
    branch_claim(&connection(), &pushed_caller(file, event_ref), run, &root)
        .unwrap_or_else(|error| unreachable!("{error:?}"))
        .workflow_ref
}

#[test]
fn the_claimed_root_is_the_file_the_api_names_for_every_documented_run_path() {
    for (run_path, head_branch, event_ref) in [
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
        let run = run(run_path, head_branch);
        let root = root(&run, ".github/workflows/ci.yml", event_ref);
        assert_eq!(
            root.as_ref().map(RootWorkflowPath::as_str),
            Some(".github/workflows/ci.yml"),
            "{run_path}"
        );
    }
}

#[test]
fn the_ambiguous_release_branch_resolves_to_the_real_file() {
    let run = run(".github/workflows/approved.yml@release.yml", "release.yml");
    let event_ref = "refs/heads/release.yml";
    assert_eq!(
        claimed(
            "approved.yml@release.yml",
            &run,
            ".github/workflows/approved.yml@release.yml",
            event_ref
        ),
        "owner/repo/.github/workflows/approved.yml@release.yml@refs/heads/release.yml"
    );
    assert_eq!(
        claimed(
            "approved.yml",
            &run,
            ".github/workflows/approved.yml",
            event_ref
        ),
        "owner/repo/.github/workflows/approved.yml@refs/heads/release.yml"
    );
}

#[test]
fn a_workflow_id_that_names_another_file_or_another_repository_path_is_refused() {
    for (run_path, api_path) in [
        (
            ".github/workflows/approved.yml",
            ".github/workflows/other.yml",
        ),
        (
            ".github/workflows/other.yml",
            ".github/workflows/approved.yml",
        ),
        (
            ".github/workflows/approved.yml@x",
            ".github/workflows/approved.yml",
        ),
        (
            "other/repo/.github/workflows/approved.yml@main",
            ".github/workflows/approved.yml",
        ),
    ] {
        let run = run(run_path, "main");
        assert!(
            root(&run, api_path, "refs/heads/main").is_none(),
            "{run_path}"
        );
    }
}

#[test]
fn a_pushed_caller_named_with_a_trailing_revision_is_not_claimed_as_the_approved_workflow() {
    for file in [
        "approved.yml@x.yml",
        "approved.yml@x",
        "approved.yml@release.yml",
    ] {
        let path = format!(".github/workflows/{file}");
        let run = run(&path, "main");
        let claim = claimed(file, &run, &path, "refs/heads/main");
        assert_eq!(
            claim,
            format!("owner/repo/.github/workflows/{file}@refs/heads/main"),
            "{file}"
        );
        assert_ne!(
            claim,
            "owner/repo/.github/workflows/approved.yml@refs/heads/main"
        );
    }
}
