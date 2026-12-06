// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use velnor_runner_github::workflow_run::{
    GitCommitIdentity, PullRequestBaseHistory, PullRequestExecutionContext,
    PullRequestExecutionError, PullRequestExecutionMismatch, PullRequestNoncePublication,
    PullRequestRetargetAcknowledgement, RootWorkflowPath, SourceMismatch, VerifiedJobWorkflowRef,
    VerifiedWorkflowSource, WorkflowRefKind, WorkflowRun, WorkflowRunError,
    verify_pull_request_execution, verify_workflow_source,
};
use velnor_runner_github::{CompleteSourceMetadata, TransportFail};

use super::common::{Script, exchange};
use super::workflow_by_id::{APPROVED, OTHER_SHA, SHA, TARGET, body, fetched, run, run_body};

fn verified(
    job_workflow_ref: &str,
    api_path: &str,
    run: &WorkflowRun,
) -> Result<VerifiedWorkflowSource, SourceMismatch> {
    let known = [job_workflow_ref
        .split_once('@')
        .map_or("", |(_, revision)| revision)];
    let root = RootWorkflowPath::from_run(fetched(api_path), run, TARGET, &known)
        .unwrap_or_else(|| unreachable!("{api_path}"));
    verify_workflow_source(
        CompleteSourceMetadata {
            owner_name: "owner",
            repository_name: "repo",
            job_workflow_ref,
            workflow_run_id: 9001,
            event_name: "push",
        },
        run,
        &root,
        TARGET,
    )
}

fn run_referencing(
    path: &str,
    head_branch: &str,
    referenced_path: &str,
    reference: Option<&str>,
) -> WorkflowRun {
    let mut entry = json!({"path": referenced_path, "sha": OTHER_SHA});
    if let Some(reference) = reference {
        entry["ref"] = json!(reference);
    }
    serde_json::from_value(run_body(path, Some(head_branch), &json!([entry])))
        .unwrap_or_else(|error| unreachable!("{error}"))
}

#[test]
fn an_approved_leaf_called_by_an_unapproved_root_is_not_the_root() {
    let job = "owner/repo/.github/workflows/approved.yml@refs/heads/release.yml";
    let run = run_referencing(
        ".github/workflows/approved.yml@release.yml",
        "release.yml",
        job,
        Some("refs/heads/release.yml"),
    );
    let as_leaf = verified(job, ".github/workflows/approved.yml@release.yml", &run)
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(as_leaf.workflow_source_sha.as_deref(), Some(OTHER_SHA));
    let as_root = verified(job, APPROVED, &run).unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(as_root.workflow_source_sha, None);
}

#[test]
fn the_three_documented_referenced_workflow_shapes_are_matched() {
    let secure = format!("owner/repo/.github/workflows/secure.yml@{OTHER_SHA}");
    for (referenced_path, reference, job) in [
        (
            "owner/repo/.github/workflows/deploy.yml@main",
            Some("refs/heads/main"),
            "owner/repo/.github/workflows/deploy.yml@refs/heads/main",
        ),
        (
            "owner/repo/.github/workflows/report.yml@v2",
            Some("refs/tags/v2"),
            "owner/repo/.github/workflows/report.yml@refs/tags/v2",
        ),
        (secure.as_str(), None, secure.as_str()),
    ] {
        let run = run_referencing(
            ".github/workflows/ci.yml",
            "main",
            referenced_path,
            reference,
        );
        let source = verified(job, ".github/workflows/ci.yml", &run)
            .unwrap_or_else(|error| panic!("{referenced_path}: {error:?}"));
        assert_eq!(
            source.workflow_source_sha.as_deref(),
            Some(OTHER_SHA),
            "{referenced_path}"
        );
    }
}

#[test]
fn a_referenced_file_named_like_its_own_revision_keeps_its_name() {
    let job = "owner/repo/.github/workflows/approved.yml@release.yml@refs/heads/release.yml";
    for referenced_path in [
        "owner/repo/.github/workflows/approved.yml@release.yml@refs/heads/release.yml",
        "owner/repo/.github/workflows/approved.yml@release.yml@release.yml",
    ] {
        let run = run_referencing(
            ".github/workflows/ci.yml",
            "release.yml",
            referenced_path,
            Some("refs/heads/release.yml"),
        );
        let source = verified(job, ".github/workflows/ci.yml", &run)
            .unwrap_or_else(|error| panic!("{referenced_path}: {error:?}"));
        assert_eq!(
            source.workflow_source_sha.as_deref(),
            Some(OTHER_SHA),
            "{referenced_path}"
        );
        let approved_job = "owner/repo/.github/workflows/approved.yml@refs/heads/release.yml";
        assert_eq!(
            verified(approved_job, ".github/workflows/ci.yml", &run),
            Err(SourceMismatch::WorkflowRef),
            "{referenced_path}"
        );
    }
}

#[test]
fn a_referenced_path_without_a_known_revision_is_refused() {
    let job = "owner/repo/.github/workflows/deploy.yml@refs/heads/main";
    for referenced_path in [
        "owner/repo/.github/workflows/deploy.yml",
        "owner/repo/.github/workflows/deploy.yml@other",
    ] {
        let run = run_referencing(
            ".github/workflows/ci.yml",
            "main",
            referenced_path,
            Some("refs/heads/main"),
        );
        assert_eq!(
            verified(job, ".github/workflows/ci.yml", &run),
            Err(SourceMismatch::WorkflowRef),
            "{referenced_path}"
        );
    }
}

fn execution_inputs() -> (
    PullRequestBaseHistory,
    PullRequestRetargetAcknowledgement,
    PullRequestNoncePublication,
    VerifiedWorkflowSource,
) {
    let history = PullRequestBaseHistory {
        number: 7,
        repository_id: 7,
        head_repository_id: 7,
        head_ref: "feature".to_owned(),
        head_sha: SHA.to_owned(),
        base_repository_id: 7,
        base_ref: "main".to_owned(),
        base_sha: SHA.to_owned(),
        updated_at: "2026-12-05T00:00:00Z".to_owned(),
        events: Vec::new(),
    };
    let acknowledgement = PullRequestRetargetAcknowledgement {
        number: 7,
        base_repository_id: 7,
        head_repository_id: 7,
        head_ref: "feature".to_owned(),
        head_sha: SHA.to_owned(),
        previous_base_ref: "other".to_owned(),
        current_base_ref: "main".to_owned(),
        event_id: "event".to_owned(),
        base_sha: SHA.to_owned(),
    };
    let publication = PullRequestNoncePublication {
        nonce: "n".repeat(32),
        commit_sha: SHA.to_owned(),
        identity: GitCommitIdentity::try_new("Velnor", "velnor@example.com")
            .unwrap_or_else(|error| unreachable!("{error:?}")),
    };
    let source = VerifiedWorkflowSource {
        repository_id: 7,
        owner_name: "owner".to_owned(),
        repository_name: "repo".to_owned(),
        workflow_run_id: 9001,
        event_name: "pull_request".to_owned(),
        head_branch: Some("feature".to_owned()),
        head_sha: SHA.to_owned(),
        job_workflow_ref: "owner/repo/.github/workflows/ci.yml@refs/pull/7/merge".to_owned(),
        job_workflow: VerifiedJobWorkflowRef {
            full_ref: "owner/repo/.github/workflows/ci.yml@refs/pull/7/merge".to_owned(),
            owner_name: "owner".to_owned(),
            repository_name: "repo".to_owned(),
            workflow_path: ".github/workflows/ci.yml".to_owned(),
            reference: "refs/pull/7/merge".to_owned(),
            kind: WorkflowRefKind::PullRequest,
        },
        workflow_source_sha: None,
        run_attempt: 1,
    };
    (history, acknowledgement, publication, source)
}

fn execution(
    run_path: &str,
    workflow: Result<velnor_runner_github::Exchange, TransportFail>,
) -> Result<(), PullRequestExecutionError> {
    let (history, acknowledgement, publication, source) = execution_inputs();
    let run = run(run_path, Some("feature"));
    let context = PullRequestExecutionContext {
        expected: TARGET,
        expected_head_repository_id: 7,
        expected_head_ref: "feature",
        expected_base_ref: "main",
        history: &history,
        acknowledgement: &acknowledgement,
        publication: &publication,
    };
    let mut script = Script::replies(Vec::new()).with_route("/actions/workflows/7", workflow);
    verify_pull_request_execution(&mut script, &run, &source, context, "token").map(|_| ())
}

#[test]
fn a_failed_workflow_lookup_is_the_error_of_the_pull_request_execution() {
    assert_eq!(
        execution(".github/workflows/ci.yml", Ok(exchange(500, "{}"))),
        Err(PullRequestExecutionError::Api(WorkflowRunError::Uncertain))
    );
    assert_eq!(
        execution(".github/workflows/ci.yml", Ok(exchange(404, "{}"))),
        Err(PullRequestExecutionError::Api(
            WorkflowRunError::HttpStatus(404)
        ))
    );
}

#[test]
fn a_workflow_id_that_names_another_file_is_refused_by_the_pull_request_execution() {
    assert_eq!(
        execution(
            ".github/workflows/other.yml",
            Ok(exchange(200, &body(7, ".github/workflows/ci.yml")))
        ),
        Err(PullRequestExecutionError::Proof(
            PullRequestExecutionMismatch::WorkflowSource
        ))
    );
}

#[test]
fn a_branch_named_after_its_own_commit_sha_still_matches_its_referenced_workflow() {
    let branch = format!("release@{OTHER_SHA}");
    let reference = format!("refs/heads/{branch}");
    let job = format!("owner/repo/.github/workflows/deploy.yml@{reference}");
    let referenced_path = format!("owner/repo/.github/workflows/deploy.yml@{branch}");
    let run = run_referencing(
        ".github/workflows/ci.yml",
        &branch,
        &referenced_path,
        Some(&reference),
    );
    let source = verified(&job, ".github/workflows/ci.yml", &run)
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(source.workflow_source_sha.as_deref(), Some(OTHER_SHA));
    let other_job = format!("owner/repo/.github/workflows/other.yml@{reference}");
    assert_eq!(
        verified(&other_job, ".github/workflows/ci.yml", &run),
        Err(SourceMismatch::WorkflowRef)
    );
}

#[test]
fn a_local_reusable_workflow_pinned_to_its_commit_matches_when_its_ref_is_the_job_ref() {
    let pinned = format!("owner/repo/.github/workflows/check.yml@{OTHER_SHA}");
    for (job_ref, reference) in [
        ("refs/heads/main", "refs/heads/main"),
        ("refs/pull/7/merge", "refs/pull/7/merge"),
    ] {
        let job = format!("owner/repo/.github/workflows/check.yml@{job_ref}");
        let run = run_referencing(".github/workflows/ci.yml", "main", &pinned, Some(reference));
        let source = verified(&job, ".github/workflows/ci.yml", &run)
            .unwrap_or_else(|error| panic!("{job_ref}: {error:?}"));
        assert_eq!(
            source.workflow_source_sha.as_deref(),
            Some(OTHER_SHA),
            "{job_ref}"
        );
    }
}

#[test]
fn a_workflow_pinned_to_a_commit_is_refused_when_its_ref_is_not_the_job_ref_or_its_commit_differs()
{
    let job = "owner/repo/.github/workflows/check.yml@refs/heads/main";
    let pinned = format!("owner/repo/.github/workflows/check.yml@{OTHER_SHA}");
    let other_sha = format!("owner/repo/.github/workflows/check.yml@{SHA}");
    for (referenced_path, reference) in [
        (pinned.as_str(), Some("refs/heads/other")),
        (pinned.as_str(), Some("refs/pull/7/merge")),
        (other_sha.as_str(), Some("refs/heads/main")),
    ] {
        let run = run_referencing(
            ".github/workflows/ci.yml",
            "main",
            referenced_path,
            reference,
        );
        assert_eq!(
            verified(job, ".github/workflows/ci.yml", &run),
            Err(SourceMismatch::WorkflowRef),
            "{referenced_path} {reference:?}"
        );
    }
}
