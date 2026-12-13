// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::workflow_run::{
    RepositoryTarget, RepositoryVisibility, WorkflowRunError, get_repository_identity,
    get_repository_scope,
};
use velnor_runner_github::{Exchange, SessionRequest, Transport, TransportFail};

#[path = "repository_scope/workflow_content.rs"]
mod workflow_content;

struct Reply(String);

impl Transport for Reply {
    fn exchange(&mut self, _request: &SessionRequest) -> Result<Exchange, TransportFail> {
        Ok(Exchange {
            status: 200,
            body: self.0.clone().into_bytes(),
        })
    }
}

fn repository(id: i64, name: &str, private: Option<bool>) -> Reply {
    let flag = private.map_or_else(String::new, |private| format!(r#","private":{private}"#));
    Reply(format!(
        r#"{{"id":{id},"name":"{name}","full_name":"owner/{name}","owner":{{"login":"owner"}}{flag}}}"#
    ))
}

fn scope(
    mut reply: Reply,
    expected: RepositoryVisibility,
) -> Result<RepositoryVisibility, WorkflowRunError> {
    get_repository_scope(
        &mut reply,
        RepositoryTarget {
            id: 42,
            owner: "owner",
            name: "repo",
            visibility: expected,
        },
        "token",
    )
    .map(|verified| verified.visibility())
}

#[test]
fn verify_repository_scope_accepts_only_the_expected_visibility() {
    use RepositoryVisibility::{Private, Public};
    assert_eq!(
        scope(repository(42, "repo", Some(true)), Private),
        Ok(Private)
    );
    assert_eq!(
        scope(repository(42, "repo", Some(false)), Private),
        Err(WorkflowRunError::VisibilityMismatch)
    );
    assert_eq!(
        scope(repository(42, "repo", Some(false)), Public),
        Ok(Public)
    );
    assert_eq!(
        scope(repository(42, "repo", Some(true)), Public),
        Err(WorkflowRunError::VisibilityMismatch)
    );
}

#[test]
fn verify_repository_scope_reads_a_response_without_the_private_flag_as_public() {
    use RepositoryVisibility::{Private, Public};
    assert_eq!(
        scope(repository(42, "repo", None), Private),
        Err(WorkflowRunError::VisibilityMismatch)
    );
    assert_eq!(scope(repository(42, "repo", None), Public), Ok(Public));
}

#[test]
fn verify_repository_scope_reports_an_identity_mismatch_before_a_visibility_mismatch() {
    for reply in [
        repository(43, "repo", Some(false)),
        repository(42, "other", Some(false)),
    ] {
        assert_eq!(
            scope(reply, RepositoryVisibility::Private),
            Err(WorkflowRunError::RepositoryMismatch)
        );
    }
}

fn identity(mut reply: Reply, expected: RepositoryVisibility) -> Result<bool, WorkflowRunError> {
    get_repository_identity(
        &mut reply,
        RepositoryTarget {
            id: 42,
            owner: "owner",
            name: "repo",
            visibility: expected,
        },
        "token",
    )
    .map(|verified| verified.is_private())
}

#[test]
fn repository_identity_reports_the_live_visibility_whatever_the_target_says() {
    use RepositoryVisibility::{Private, Public};
    for expected in [Private, Public] {
        assert_eq!(
            identity(repository(42, "repo", Some(true)), expected),
            Ok(true)
        );
        assert_eq!(
            identity(repository(42, "repo", Some(false)), expected),
            Ok(false)
        );
        assert_eq!(identity(repository(42, "repo", None), expected), Ok(false));
    }
}

#[test]
fn repository_identity_refuses_any_identity_mismatch() {
    let foreign_owner = Reply(
        r#"{"id":42,"name":"repo","full_name":"elsewhere/repo","owner":{"login":"elsewhere"},"private":false}"#
            .to_owned(),
    );
    let foreign_full_name = Reply(
        r#"{"id":42,"name":"repo","full_name":"owner/other","owner":{"login":"owner"},"private":false}"#
            .to_owned(),
    );
    for reply in [
        repository(43, "repo", Some(false)),
        repository(42, "other", Some(false)),
        foreign_owner,
        foreign_full_name,
    ] {
        assert_eq!(
            identity(reply, RepositoryVisibility::Private),
            Err(WorkflowRunError::RepositoryMismatch)
        );
    }
}
