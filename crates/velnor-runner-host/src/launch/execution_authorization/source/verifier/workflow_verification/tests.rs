// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::workflow_path;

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
