// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use velnor_runner_github::{Exchange, SessionRequest, SourceMetadata, Transport, TransportFail};

use super::{SourceBlock, authorize_source};
use crate::config::{
    ConnectionId, KeychainReference, RepositoryConnection, ScaleSetSelector, SourcePolicy,
    SourcePolicyMode, WorkflowEvent,
};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

struct Routes {
    run: String,
    workflow: (u16, String),
}

impl Transport for Routes {
    fn exchange(&mut self, request: &SessionRequest) -> Result<Exchange, TransportFail> {
        let (status, body) = if request.path.ends_with("/actions/runs/100") {
            (200, self.run.clone())
        } else if request.path.ends_with("/actions/workflows/1") {
            self.workflow.clone()
        } else {
            (404, "{}".to_owned())
        };
        Ok(Exchange {
            status,
            body: body.into_bytes(),
        })
    }
}

fn connection() -> RepositoryConnection {
    RepositoryConnection::try_new(
        ConnectionId::parse("conn-test-1").unwrap_or_else(|e| unreachable!("{e:?}")),
        42,
        "owner/repo".to_owned(),
        KeychainReference::parse("keychain:velnor.test/conn-test-1")
            .unwrap_or_else(|e| unreachable!("{e:?}")),
        ScaleSetSelector::try_new(
            "ubuntu-26.04-scale-set",
            &["velnor".to_owned(), "ubuntu-26.04-scale-set".to_owned()],
        )
        .unwrap_or_else(|e| unreachable!("{e:?}")),
        SourcePolicy::try_new(
            SourcePolicyMode::BranchRestricted,
            vec!["main".to_owned(), "release.yml".to_owned()],
            Vec::new(),
            vec![WorkflowEvent::Push],
            Vec::new(),
        )
        .unwrap_or_else(|e| unreachable!("{e:?}")),
    )
    .unwrap_or_else(|e| unreachable!("{e:?}"))
}

fn routes(run_path: &str, head_branch: &str, workflow: (u16, String)) -> Routes {
    let repository = json!({
        "id": 42,
        "name": "repo",
        "full_name": "owner/repo",
        "owner": { "login": "owner" }
    });
    Routes {
        run: json!({
            "id": 100,
            "event": "push",
            "head_branch": head_branch,
            "head_sha": SHA,
            "path": run_path,
            "workflow_id": 1,
            "run_attempt": 1,
            "repository": repository,
            "head_repository": repository,
            "referenced_workflows": []
        })
        .to_string(),
        workflow,
    }
}

fn found(path: &str) -> (u16, String) {
    (200, json!({"id": 1, "path": path}).to_string())
}

fn authorize(job_workflow_ref: &str, transport: &mut Routes) -> Result<String, SourceBlock> {
    let source = SourceMetadata {
        owner_name: Some("owner".to_owned()),
        repository_name: Some("repo".to_owned()),
        job_workflow_ref: Some(job_workflow_ref.to_owned()),
        workflow_run_id: Some(100),
        event_name: Some("push".to_owned()),
    };
    authorize_source(&connection(), &source, "token", transport)
        .map(|verified| verified.job_workflow.workflow_path)
}

const CI_JOB: &str = "owner/repo/.github/workflows/ci.yml@refs/heads/main";

#[test]
fn a_failed_workflow_lookup_blocks_the_authorization_and_is_never_replaced_by_the_run_path() {
    let ci = ".github/workflows/ci.yml";
    assert_eq!(
        authorize(CI_JOB, &mut routes(ci, "main", found(ci))),
        Ok(ci.to_owned())
    );
    for (workflow, expected) in [
        ((500, "{}".to_owned()), SourceBlock::ApiUnavailable),
        ((404, "{}".to_owned()), SourceBlock::SourceMismatch),
        (
            (200, "not json".to_owned()),
            SourceBlock::ResponseUnreadable,
        ),
    ] {
        assert_eq!(
            authorize(CI_JOB, &mut routes(ci, "main", workflow.clone())),
            Err(expected),
            "{workflow:?}"
        );
    }
}

#[test]
fn a_workflow_id_that_names_another_file_blocks_the_authorization() {
    let result = authorize(
        CI_JOB,
        &mut routes(
            ".github/workflows/ci.yml",
            "main",
            found(".github/workflows/other.yml"),
        ),
    );
    assert_eq!(result, Err(SourceBlock::SourceMismatch));
}

#[test]
fn the_ambiguous_release_branch_is_authorized_only_as_the_file_the_api_names() {
    let job = "owner/repo/.github/workflows/approved.yml@refs/heads/release.yml";
    let run_path = ".github/workflows/approved.yml@release.yml";
    let real_file = authorize(job, &mut routes(run_path, "release.yml", found(run_path)));
    assert_eq!(real_file, Err(SourceBlock::SourceMismatch));
    let approved = authorize(
        job,
        &mut routes(
            run_path,
            "release.yml",
            found(".github/workflows/approved.yml"),
        ),
    );
    assert_eq!(approved, Ok(".github/workflows/approved.yml".to_owned()));
}
