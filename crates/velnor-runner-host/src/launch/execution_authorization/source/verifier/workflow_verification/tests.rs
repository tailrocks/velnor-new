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
fn the_three_documented_referenced_shapes_lose_only_their_own_revision() {
    let sha_path = format!("owner/repo/.github/workflows/secure.yml@{SHA}");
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
            "owner/repo/.github/workflows/report.yml@v2",
            Some("refs/tags/v2"),
            ".github/workflows/report.yml",
        ),
        (
            "owner/repo/.github/workflows/deploy.yml@release@2",
            Some("refs/heads/release@2"),
            ".github/workflows/deploy.yml",
        ),
        (sha_path.as_str(), None, ".github/workflows/secure.yml"),
    ] {
        assert_eq!(
            referenced_workflow_path(&referenced(path, reference), "owner", "repo", &|_| false)
                .unwrap_or_else(|e| unreachable!("{e:?}")),
            expected,
            "{path}"
        );
    }
}

#[test]
fn a_referenced_file_named_like_its_own_revision_keeps_its_name() {
    for path in [
        "owner/repo/.github/workflows/approved.yml@release.yml@refs/heads/release.yml",
        "owner/repo/.github/workflows/approved.yml@release.yml@release.yml",
    ] {
        assert_eq!(
            referenced_workflow_path(
                &referenced(path, Some("refs/heads/release.yml")),
                "owner",
                "repo",
                &|_| false
            )
            .unwrap_or_else(|e| unreachable!("{e:?}")),
            ".github/workflows/approved.yml@release.yml",
            "{path}"
        );
    }
}

#[test]
fn a_referenced_path_without_a_known_revision_is_refused() {
    for path in [
        "owner/repo/.github/workflows/approved.yml",
        "owner/repo/.github/workflows/approved.yml@x",
        "owner/repo/.github/workflows/approved.yml@x.yml",
        "owner/repo/.github/workflows/approved.yml@release.yml",
    ] {
        for reference in [Some("refs/heads/main"), None] {
            assert!(
                referenced_workflow_path(&referenced(path, reference), "owner", "repo", &|_| false)
                    .is_err(),
                "{path} {reference:?}"
            );
        }
    }
}

#[test]
fn a_referenced_path_with_two_readings_is_the_one_the_closure_knows() {
    let branch = format!("release@{SHA}");
    let reference = format!("refs/heads/{branch}");
    let path = format!("owner/repo/.github/workflows/x.yml@{branch}");
    let entry = referenced(&path, Some(&reference));
    for (leaf, expected) in [
        (".github/workflows/x.yml", Some(".github/workflows/x.yml")),
        (
            ".github/workflows/x.yml@release",
            Some(".github/workflows/x.yml@release"),
        ),
        (".github/workflows/other.yml", None),
        ("", None),
    ] {
        assert_eq!(
            referenced_workflow_path(&entry, "owner", "repo", &|path| path == leaf)
                .ok()
                .as_deref(),
            expected,
            "{leaf}"
        );
    }
}

#[test]
fn a_middle_workflow_with_two_readings_resolves_to_the_one_the_approved_closure_has() {
    let branch = format!("release@{SHA}");
    let reference = format!("refs/heads/{branch}");
    let path = format!("owner/repo/.github/workflows/middle.yml@{branch}");
    let entry = referenced(&path, Some(&reference));
    let resolved = |approved: &'static [&'static str]| {
        referenced_workflow_path(&entry, "owner", "repo", &|path| approved.contains(&path)).ok()
    };
    assert_eq!(
        resolved(&[".github/workflows/middle.yml"]).as_deref(),
        Some(".github/workflows/middle.yml")
    );
    assert_eq!(
        resolved(&[".github/workflows/middle.yml@release"]).as_deref(),
        Some(".github/workflows/middle.yml@release")
    );
    assert_eq!(
        resolved(&[
            ".github/workflows/middle.yml",
            ".github/workflows/middle.yml@release"
        ]),
        None
    );
    assert_eq!(resolved(&[]), None);
}
