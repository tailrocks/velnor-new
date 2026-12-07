// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

const MARKER: &str = ".github/workflows/";

#[must_use]
pub fn split_qualified(workflow_ref_tail: &str) -> Option<(&str, &str)> {
    let marker_end = workflow_ref_tail.find(MARKER)? + MARKER.len();
    let rest = &workflow_ref_tail[marker_end..];
    let at = if let Some(slash) = rest.find('/') {
        rest[..slash].rfind('@')?
    } else {
        let at = rest.rfind('@')?;
        commit_sha(&rest[at + 1..]).then_some(at)?
    };
    let end = marker_end + at;
    let (path, reference) = (&workflow_ref_tail[..end], &workflow_ref_tail[end + 1..]);
    (!reference.is_empty()).then_some((path, reference))
}

#[must_use]
pub fn strip_known_revision<'a>(path: &'a str, known_revisions: &[&str]) -> Option<&'a str> {
    known_revisions
        .iter()
        .filter(|revision| !revision.is_empty())
        .find_map(|revision| path.strip_suffix(revision)?.strip_suffix('@'))
}

fn commit_sha(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::{split_qualified, strip_known_revision};

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn a_ref_with_an_at_sign_is_read_whole() {
        assert_eq!(
            split_qualified(".github/workflows/ci.yml@refs/heads/release@2"),
            Some((".github/workflows/ci.yml", "refs/heads/release@2"))
        );
    }

    #[test]
    fn a_qualified_ref_ends_the_path_at_the_last_at_sign_before_its_first_slash() {
        assert_eq!(
            split_qualified(".github/workflows/a.yaml@b.yml@refs/heads/x.yml@y"),
            Some((".github/workflows/a.yaml@b.yml", "refs/heads/x.yml@y"))
        );
    }

    #[test]
    fn a_ref_that_is_a_commit_sha_ends_the_path_at_the_last_at_sign() {
        let tail = format!(".github/workflows/ci.yml@{SHA}");
        assert_eq!(
            split_qualified(&tail),
            Some((".github/workflows/ci.yml", SHA))
        );
        let tail = format!(".github/workflows/ci.yml@x.yml@{SHA}");
        assert_eq!(
            split_qualified(&tail),
            Some((".github/workflows/ci.yml@x.yml", SHA))
        );
    }

    #[test]
    fn a_value_without_a_qualified_ref_is_never_guessed_into_a_path_and_a_ref() {
        for value in [
            ".github/workflows/ci.yml@release@2",
            ".github/workflows/ci.yml@main",
            ".github/workflows/approved.yml@x",
            ".github/workflows/approved.yml@x.yml",
            ".github/workflows/approved.yml@release.yml",
        ] {
            assert_eq!(split_qualified(value), None, "{value}");
        }
    }

    #[test]
    fn a_file_name_with_an_at_sign_is_part_of_the_path() {
        assert_eq!(
            split_qualified(".github/workflows/ci@2.yml@refs/heads/main"),
            Some((".github/workflows/ci@2.yml", "refs/heads/main"))
        );
    }

    #[test]
    fn a_value_without_the_marker_or_the_ref_is_refused() {
        for value in [
            "",
            "ci.yml@refs/heads/main",
            ".github/workflows/ci.yml",
            ".github/workflows/ci.yml@",
        ] {
            assert_eq!(split_qualified(value), None, "{value}");
        }
    }

    #[test]
    fn only_a_known_revision_is_stripped_from_a_path() {
        let known = ["refs/heads/main", "main"];
        for value in [
            ".github/workflows/ci.yml@main",
            ".github/workflows/ci.yml@refs/heads/main",
        ] {
            assert_eq!(
                strip_known_revision(value, &known),
                Some(".github/workflows/ci.yml"),
                "{value}"
            );
        }
        for value in [
            ".github/workflows/approved.yml@x",
            ".github/workflows/approved.yml@x.yml",
            ".github/workflows/approved.yml@release.yml",
            ".github/workflows/approved.yml",
            ".github/workflows/approved.ymlmain",
        ] {
            assert_eq!(strip_known_revision(value, &known), None, "{value}");
        }
    }

    #[test]
    fn an_empty_revision_never_matches() {
        assert_eq!(
            strip_known_revision(".github/workflows/ci.yml@main", &[""]),
            None
        );
        assert_eq!(
            strip_known_revision(".github/workflows/ci.yml@", &[""]),
            None
        );
    }

    #[test]
    fn a_file_named_like_its_revision_loses_only_the_appended_revision() {
        let known = ["refs/heads/release.yml", "release.yml"];
        for value in [
            ".github/workflows/approved.yml@release.yml@refs/heads/release.yml",
            ".github/workflows/approved.yml@release.yml@release.yml",
        ] {
            assert_eq!(
                strip_known_revision(value, &known),
                Some(".github/workflows/approved.yml@release.yml"),
                "{value}"
            );
        }
        assert_eq!(
            strip_known_revision(".github/workflows/approved.yml@release.yml", &known),
            Some(".github/workflows/approved.yml")
        );
    }
}
