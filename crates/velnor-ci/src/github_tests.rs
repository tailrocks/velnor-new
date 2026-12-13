// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::Repo;

#[test]
fn repository_names_allow_leading_dots_except_dot_segments() {
    assert!(Repo::parse("owner/.github").is_ok());
    assert!(Repo::parse("owner/.github-private").is_ok());
    assert!(Repo::parse("owner/repo..name").is_ok());
    assert!(Repo::parse("owner/.").is_err());
    assert!(Repo::parse("owner/..").is_err());
}
