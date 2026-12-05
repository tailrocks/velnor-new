// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

const MARKER: &str = ".github/workflows/";

#[must_use]
pub fn split(workflow_ref_tail: &str) -> Option<(&str, &str)> {
    let marker_end = workflow_ref_tail.find(MARKER)? + MARKER.len();
    let rest = &workflow_ref_tail[marker_end..];
    let file_name_part = rest.find('/').map_or(rest, |slash| &rest[..slash]);
    let at = if rest.contains('/') {
        file_name_part.rfind('@')?
    } else {
        file_name_part
            .match_indices('@')
            .map(|(at, _)| at)
            .find(|&at| {
                matches!(
                    std::path::Path::new(&file_name_part[..at])
                        .extension()
                        .and_then(std::ffi::OsStr::to_str),
                    Some("yml" | "yaml")
                )
            })?
    };
    let end = marker_end + at;
    let (path, reference) = (&workflow_ref_tail[..end], &workflow_ref_tail[end + 1..]);
    (!reference.is_empty()).then_some((path, reference))
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn a_ref_with_an_at_sign_is_read_whole() {
        assert_eq!(
            split(".github/workflows/ci.yml@refs/heads/release@2"),
            Some((".github/workflows/ci.yml", "refs/heads/release@2"))
        );
    }

    #[test]
    fn the_path_ends_at_the_first_at_sign_after_the_file_extension() {
        assert_eq!(
            split(".github/workflows/ci.yml@release@2"),
            Some((".github/workflows/ci.yml", "release@2"))
        );
        assert_eq!(
            split(".github/workflows/ci.yaml@release@2"),
            Some((".github/workflows/ci.yaml", "release@2"))
        );
    }

    #[test]
    fn a_qualified_ref_ends_the_path_at_the_last_at_sign_before_its_first_slash() {
        assert_eq!(
            split(".github/workflows/a.yaml@b.yml@refs/heads/x.yml@y"),
            Some((".github/workflows/a.yaml@b.yml", "refs/heads/x.yml@y"))
        );
    }

    #[test]
    fn a_file_name_with_an_at_sign_is_part_of_the_path() {
        assert_eq!(
            split(".github/workflows/ci@2.yml@refs/heads/main"),
            Some((".github/workflows/ci@2.yml", "refs/heads/main"))
        );
        assert_eq!(
            split(".github/workflows/ci@2.yml@main"),
            Some((".github/workflows/ci@2.yml", "main"))
        );
    }

    #[test]
    fn a_value_without_the_marker_or_the_ref_is_refused() {
        for value in [
            "",
            "ci.yml@main",
            ".github/workflows/ci.yml",
            ".github/workflows/ci.yml@",
        ] {
            assert_eq!(split(value), None, "{value}");
        }
    }
}
