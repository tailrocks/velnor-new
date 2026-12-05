// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::workflow_run::ReferencedWorkflow;

use super::{referenced_workflow_path, workflow_path};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn referenced(path: &str, reference: Option<&str>) -> ReferencedWorkflow {
    ReferencedWorkflow {
        path: path.to_owned(),
        sha: SHA.to_owned(),
        reference: reference.map(str::to_owned),
    }
}

#[test]
fn a_ref_containing_an_at_sign_yields_the_workflow_path() {
    assert_eq!(
        workflow_path(
            "owner/repo/.github/workflows/ci.yml@refs/heads/release@2",
            "owner",
            "repo"
        )
        .unwrap_or_else(|e| unreachable!("{e:?}")),
        ".github/workflows/ci.yml"
    );
}

#[test]
fn a_file_name_containing_an_at_sign_stays_in_the_path() {
    assert_eq!(
        workflow_path(
            "owner/repo/.github/workflows/ci@2.yml@refs/heads/main",
            "owner",
            "repo"
        )
        .unwrap_or_else(|e| unreachable!("{e:?}")),
        ".github/workflows/ci@2.yml"
    );
}

#[test]
fn a_referenced_path_loses_only_its_own_revision() {
    for (path, reference, expected) in [
        (
            "owner/repo/.github/workflows/deploy.yml@main",
            Some("refs/heads/main"),
            ".github/workflows/deploy.yml",
        ),
        (
            "owner/repo/.github/workflows/deploy.yml@refs/heads/main",
            Some("refs/heads/main"),
            ".github/workflows/deploy.yml",
        ),
        (
            "owner/repo/.github/workflows/deploy.yml@v1",
            Some("refs/tags/v1"),
            ".github/workflows/deploy.yml",
        ),
        (
            "owner/repo/.github/workflows/deploy.yml@release@2",
            Some("refs/heads/release@2"),
            ".github/workflows/deploy.yml",
        ),
        (
            "owner/repo/.github/workflows/deploy.yml",
            None,
            ".github/workflows/deploy.yml",
        ),
    ] {
        assert_eq!(
            referenced_workflow_path(&referenced(path, reference), "owner", "repo")
                .unwrap_or_else(|e| unreachable!("{e:?}")),
            expected,
            "{path}"
        );
    }
}

#[test]
fn a_referenced_path_that_only_ends_in_a_revision_like_name_stays_whole() {
    for name in [
        "approved.yml@x",
        "approved.yml@x.yml",
        "approved.yml@release.yml",
    ] {
        let path = format!("owner/repo/.github/workflows/{name}");
        for reference in [Some("refs/heads/main"), None] {
            assert_eq!(
                referenced_workflow_path(&referenced(&path, reference), "owner", "repo")
                    .unwrap_or_else(|e| unreachable!("{e:?}")),
                format!(".github/workflows/{name}"),
                "{path} {reference:?}"
            );
        }
    }
}
