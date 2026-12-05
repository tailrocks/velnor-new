// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::workflow_path;
use crate::ProbeError;

const REPOSITORY: &str = "owner/repo";

fn code(workflow_ref: &str) -> &'static str {
    match workflow_path(workflow_ref, REPOSITORY) {
        Err(ProbeError::Invalid(code)) => code,
        other => unreachable!("{other:?}"),
    }
}

#[test]
fn a_ref_containing_an_at_sign_yields_the_workflow_path() {
    assert_eq!(
        workflow_path(
            "owner/repo/.github/workflows/ci.yml@refs/heads/release@2",
            REPOSITORY
        )
        .unwrap_or_else(|e| unreachable!("{e:?}")),
        ".github/workflows/ci.yml"
    );
}

#[test]
fn a_value_without_an_at_sign_is_a_ref_error() {
    assert_eq!(
        code("owner/repo/.github/workflows/ci.yml"),
        "job_hook_workflow_ref"
    );
}

#[test]
fn another_repository_is_a_repository_error() {
    assert_eq!(
        code("other/repo/.github/workflows/ci.yml@refs/heads/main"),
        "job_hook_workflow_repository"
    );
}

#[test]
fn a_path_problem_or_an_empty_ref_is_a_path_error() {
    for value in [
        "owner/repo/.github/workflows/../ci.yml@refs/heads/main",
        "owner/repo/.github/workflows/a..b.yml@refs/heads/main",
        "owner/repo/other/ci.yml@refs/heads/main",
        "owner/repo/.github/workflows/ci.yml@",
    ] {
        assert_eq!(code(value), "job_hook_workflow_path", "{value}");
    }
}

#[test]
fn the_checks_run_in_the_order_ref_then_repository_then_path() {
    assert_eq!(
        code("other/repo/.github/workflows/ci.yml"),
        "job_hook_workflow_ref"
    );
    for value in [
        "other/repo/.github/workflows/../ci.yml@refs/heads/main",
        "other/repo/.github/workflows/ci.yml@",
    ] {
        assert_eq!(code(value), "job_hook_workflow_repository", "{value}");
    }
}
