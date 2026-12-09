// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::StoredWorkflowRef;

#[test]
fn a_ref_containing_an_at_sign_is_read_whole() {
    let parsed =
        StoredWorkflowRef::parse("owner/repo/.github/workflows/ci.yml@refs/heads/release@2")
            .unwrap_or_else(|| unreachable!("parsed"));
    assert_eq!(
        (
            parsed.owner,
            parsed.repository,
            parsed.path,
            parsed.reference
        ),
        (
            "owner",
            "repo",
            ".github/workflows/ci.yml",
            "refs/heads/release@2"
        )
    );
}

#[test]
fn a_file_name_containing_an_at_sign_stays_in_the_path() {
    let parsed = StoredWorkflowRef::parse("owner/repo/.github/workflows/ci@2.yml@refs/heads/main")
        .unwrap_or_else(|| unreachable!("parsed"));
    assert_eq!(parsed.path, ".github/workflows/ci@2.yml");
    assert_eq!(parsed.reference, "refs/heads/main");
}
