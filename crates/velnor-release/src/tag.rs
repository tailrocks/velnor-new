// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::ReleaseError;
use crate::error_family::FamilyError;
use crate::git_ref;

pub(crate) const VERSION: &str = "{{ version }}";
pub(crate) const PACKAGE_WILDCARD: &str = "{{ package }}";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TagPattern(String);

impl TagPattern {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub(crate) fn instantiate(&self, package: &str) -> TagPattern {
        TagPattern(self.0.replace(PACKAGE_WILDCARD, package))
    }

    #[must_use]
    pub(crate) fn ends_with_version(&self) -> bool {
        self.0.ends_with(VERSION)
    }

    #[must_use]
    pub(crate) fn may_collide(&self, other: &TagPattern) -> bool {
        match (self.0.split_once(VERSION), other.0.split_once(VERSION)) {
            (None, None) => self.0 == other.0,
            (Some(variable), None) => fixed_renders(&other.0, variable),
            (None, Some(variable)) => fixed_renders(&self.0, variable),
            (Some(first), Some(second)) => variable_overlap(first, second),
        }
    }
}

fn version_chars(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
}

fn version_like(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit()) && version_chars(text)
}

fn fixed_renders(fixed: &str, (prefix, suffix): (&str, &str)) -> bool {
    fixed
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_suffix(suffix))
        .is_some_and(version_like)
}

fn variable_overlap(first: (&str, &str), second: (&str, &str)) -> bool {
    let ((short, short_suffix), (long, long_suffix)) = if first.0.len() <= second.0.len() {
        (first, second)
    } else {
        (second, first)
    };
    let Some(prefix_gap) = long.strip_prefix(short) else {
        return false;
    };
    let suffix_gap = long_suffix
        .strip_suffix(short_suffix)
        .or_else(|| short_suffix.strip_suffix(long_suffix));
    suffix_gap.is_some_and(|gap| {
        (prefix_gap.is_empty() || version_like(prefix_gap)) && version_chars(gap)
    })
}

pub(crate) fn render(template: &str, package: &str) -> Option<TagPattern> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find(['{', '}']) {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];
        let inner = tail.strip_prefix("{{")?;
        let close = inner.find("}}")?;
        match inner[..close].trim() {
            "package" => out.push_str(package),
            "version" => out.push_str(VERSION),
            _ => return None,
        }
        rest = &inner[close + 2..];
    }
    out.push_str(rest);
    if out.matches(VERSION).count() > 1 {
        return None;
    }
    let example = out
        .replace(VERSION, "0.0.0-0+0")
        .replace(PACKAGE_WILDCARD, "package");
    (is_tag_name(&example) && git_ref::is_valid(&format!("refs/tags/{example}")))
        .then_some(TagPattern(out))
}

#[must_use]
pub fn is_tag_name(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with(['.', '-'])
        && !text.ends_with('.')
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'+'))
}

#[must_use]
pub fn is_valid_tag_ref(tag: &str) -> bool {
    git_ref::is_valid(&format!("refs/tags/{tag}"))
}

pub(crate) fn checked(
    template: &str,
    package: &str,
    root: &str,
    named: Option<&str>,
) -> Result<TagPattern, ReleaseError> {
    let pattern = render(template, package).ok_or_else(|| ReleaseError::InvalidTagTemplate {
        root: root.to_owned(),
        package: named.map(str::to_owned),
        template: template.to_owned(),
    })?;
    if pattern.as_str().contains("{{ version }}") {
        Ok(pattern)
    } else {
        Err(ReleaseError::TagTemplateWithoutVersion {
            root: root.to_owned(),
            package: named.map(str::to_owned),
        })
    }
}

pub(crate) fn family(template: &str) -> Result<TagPattern, FamilyError> {
    let pattern = render(template, PACKAGE_WILDCARD).ok_or_else(|| FamilyError::InvalidTag {
        template: template.to_owned(),
    })?;
    if pattern.as_str().contains(PACKAGE_WILDCARD) {
        return Err(FamilyError::TagWithPackage {
            template: template.to_owned(),
        });
    }
    if pattern.as_str().contains(VERSION) {
        Ok(pattern)
    } else {
        Err(FamilyError::InvalidTag {
            template: template.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{TagPattern, is_valid_tag_ref};

    #[test]
    fn is_valid_tag_ref_accepts_safe_tags_and_refuses_bad_refs() {
        for valid in [
            "v1.2.3",
            "1.2.3",
            "tools-v0.1.0",
            "preview-0123456789abcdef0123456789abcdef01234567",
            "v1.2.3+build.1",
            "pkg/v1.2.3",
            "-v1.2.3",
            "@",
        ] {
            assert!(is_valid_tag_ref(valid), "{valid}");
        }
        for invalid in [
            "",
            "v1..2",
            "v1.2.lock",
            "v1 2",
            ".v1",
            "v1.",
            "v1/",
            "@{foo}",
            "v1/@{2}",
            "v1\u{0007}2",
            "v1~2",
            "v1^2",
            "v1:2",
            "v1?2",
            "v1*2",
            "v1[2",
            "v1\\2",
            "v1//2",
        ] {
            assert!(!is_valid_tag_ref(invalid), "{invalid}");
        }
    }

    #[test]
    fn fixed_tags_collide_only_with_matching_version_like_values() {
        for (first, second, collision) in [
            ("vabc", "v{{ version }}", false),
            ("v1.2.3", "v{{ version }}", true),
            ("v1.2.3_z", "v{{ version }}", false),
            ("v1.2.3_z", "v{{ version }}_z", true),
            ("v1.2.3", "x{{ version }}", false),
            ("v1.2.3", "v1.2.3", true),
            ("v1.2.3", "v2.0.0", false),
            ("v", "v{{ version }}", false),
        ] {
            let first = TagPattern(first.to_owned());
            let second = TagPattern(second.to_owned());
            assert_eq!(
                first.may_collide(&second),
                collision,
                "{first:?} / {second:?}"
            );
            assert_eq!(
                second.may_collide(&first),
                collision,
                "{second:?} / {first:?}"
            );
        }
    }
}
