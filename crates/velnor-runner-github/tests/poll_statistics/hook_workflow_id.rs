// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::TransportFail;
use velnor_runner_github::workflow_run::{HookSourceError, WorkflowRunError};

use super::common::exchange;
use super::hook_event_ref::{
    CI, DEPLOY_SHA, compare_referencing, compare_replying, compare_with, input_bytes, input_for,
};

#[test]
fn a_run_whose_file_is_named_like_a_revision_is_not_the_approved_root() {
    let root = "owner/repo/.github/workflows/approved.yml@refs/heads/main";
    for file in [
        "approved.yml@x",
        "approved.yml@x.yml",
        "approved.yml@release.yml",
    ] {
        let path = format!(".github/workflows/{file}");
        let bytes = input_for("push", "refs/heads/main", "approved.yml", root);
        let result = compare_with(
            &bytes,
            "push",
            (&path, &path),
            "owner/repo/.github/workflows/deploy.yml@main",
            Some("main"),
        );
        assert_eq!(result, Err(HookSourceError::Mismatch), "{file}");
    }
    let bytes = input_for("push", "refs/heads/main", "approved.yml", root);
    let accepted = compare_with(
        &bytes,
        "push",
        (
            ".github/workflows/approved.yml@main",
            ".github/workflows/approved.yml",
        ),
        "owner/repo/.github/workflows/deploy.yml@main",
        Some("main"),
    );
    assert!(accepted.is_ok(), "{accepted:?}");
}

#[test]
fn the_ambiguous_release_branch_root_is_accepted_only_as_the_file_the_api_names() {
    let path = ".github/workflows/approved.yml@release.yml";
    let real = "owner/repo/.github/workflows/approved.yml@release.yml@refs/heads/release.yml";
    let bytes = input_for(
        "push",
        "refs/heads/release.yml",
        "approved.yml@release.yml",
        real,
    );
    let accepted = compare_with(
        &bytes,
        "push",
        (path, path),
        "owner/repo/.github/workflows/deploy.yml@release.yml",
        Some("release.yml"),
    );
    assert!(accepted.is_ok(), "{accepted:?}");
    let approved = "owner/repo/.github/workflows/approved.yml@refs/heads/release.yml";
    let alias = input_for("push", "refs/heads/release.yml", "approved.yml", approved);
    let refused = compare_with(
        &alias,
        "push",
        (path, path),
        "owner/repo/.github/workflows/deploy.yml@release.yml",
        Some("release.yml"),
    );
    assert_eq!(refused, Err(HookSourceError::Mismatch));
}

#[test]
fn a_workflow_id_that_names_another_file_is_a_mismatch() {
    let other = "owner/repo/.github/workflows/other.yml@refs/heads/main";
    let bytes = input_for("push", "refs/heads/main", "other.yml", other);
    let result = compare_with(
        &bytes,
        "push",
        (
            ".github/workflows/approved.yml",
            ".github/workflows/other.yml",
        ),
        "owner/repo/.github/workflows/deploy.yml@main",
        Some("main"),
    );
    assert_eq!(result, Err(HookSourceError::Mismatch));
}

#[test]
fn a_failed_workflow_lookup_is_returned_and_never_replaced_by_the_run_path() {
    let bytes = input_bytes("push", "refs/heads/main");
    for (reply, expected) in [
        (Ok(exchange(500, "{}")), WorkflowRunError::Uncertain),
        (Ok(exchange(404, "{}")), WorkflowRunError::HttpStatus(404)),
        (Ok(exchange(200, "not json")), WorkflowRunError::Malformed),
        (Err(TransportFail::Timeout), WorkflowRunError::Uncertain),
    ] {
        let result = compare_replying(
            &bytes,
            "push",
            CI,
            (
                "owner/repo/.github/workflows/deploy.yml@main",
                "refs/heads/main",
            ),
            Some("main"),
            reply,
        );
        assert_eq!(result, Err(HookSourceError::Api(expected)));
    }
}

#[test]
fn a_reusable_workflow_whose_file_name_ends_in_a_revision_like_name_is_matched_whole() {
    let job = "owner/repo/.github/workflows/deploy.yml@x.yml@refs/heads/main";
    let bytes = input_for("push", "refs/heads/main", "ci.yml", job);
    for referenced_path in [
        "owner/repo/.github/workflows/deploy.yml@x.yml@main",
        "owner/repo/.github/workflows/deploy.yml@x.yml@refs/heads/main",
    ] {
        let facts = compare_referencing(
            &bytes,
            "push",
            (".github/workflows/ci.yml@refs/heads/main", CI),
            (referenced_path, "refs/heads/main"),
            Some("main"),
        )
        .unwrap_or_else(|error| panic!("{referenced_path}: {error:?}"));
        assert_eq!(facts.job_workflow(), (job, Some(DEPLOY_SHA)));
    }
    let approved = "owner/repo/.github/workflows/deploy.yml@refs/heads/main";
    let approved_bytes = input_for("push", "refs/heads/main", "ci.yml", approved);
    let aliased = compare_referencing(
        &approved_bytes,
        "push",
        (".github/workflows/ci.yml@refs/heads/main", CI),
        (
            "owner/repo/.github/workflows/deploy.yml@x.yml@main",
            "refs/heads/main",
        ),
        Some("main"),
    );
    assert_eq!(aliased, Err(HookSourceError::Mismatch));
}

#[test]
fn a_referenced_workflow_path_without_a_known_revision_is_refused() {
    for referenced_path in [
        "owner/repo/.github/workflows/deploy.yml",
        "owner/repo/.github/workflows/deploy.yml@x.yml",
    ] {
        let bytes = input_bytes("push", "refs/heads/main");
        let result = compare_referencing(
            &bytes,
            "push",
            (".github/workflows/ci.yml@refs/heads/main", CI),
            (referenced_path, "refs/heads/main"),
            Some("main"),
        );
        assert_eq!(result, Err(HookSourceError::Mismatch), "{referenced_path}");
    }
}

#[test]
fn a_hook_root_that_is_not_the_file_the_api_names_is_a_mismatch_even_for_a_reusable_job() {
    let other = ".github/workflows/other.yml";
    let bytes = input_bytes("push", "refs/heads/main");
    let result = compare_with(
        &bytes,
        "push",
        (other, other),
        "owner/repo/.github/workflows/deploy.yml@main",
        Some("main"),
    );
    assert_eq!(result, Err(HookSourceError::Mismatch));
}
