// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::borrow::Cow;
use std::fmt;

use crate::release_runners::{LEGACY_HOSTED_LABELS, ReleaseRunners, RunnerArch};
use crate::runner_refusal::{refused, refused_runner_label};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidId {
    pub kind: &'static str,
    pub value: String,
}

impl fmt::Display for InvalidId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid {}: {:?}", self.kind, self.value)?;
        if self.kind == "RunnerLabel"
            && let Some(refusal) = refused_runner_label(&self.value)
        {
            write!(f, ": {refusal}")?;
        }
        Ok(())
    }
}

impl std::error::Error for InvalidId {}

macro_rules! id {
    ($name:ident, $valid:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Cow<'static, str>);

        impl $name {
            pub fn new(value: impl Into<String>) -> Result<Self, InvalidId> {
                let value = value.into();
                if $valid(value.as_bytes()) {
                    Ok(Self(Cow::Owned(value)))
                } else {
                    Err(InvalidId {
                        kind: stringify!($name),
                        value,
                    })
                }
            }

            #[must_use]
            pub const fn from_static(value: &'static str) -> Self {
                assert!($valid(value.as_bytes()), "invalid static id");
                Self(Cow::Borrowed(value))
            }

            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id!(RepoPath, repo_path);
id!(PathGlob, repo_path);
id!(PackageName, text);
id!(TargetName, text);
id!(RunnerLabel, runner_label);
id!(JobId, identifier);
id!(RootSlug, slug);
id!(HelperVersion, version);
id!(CommitSha, commit_sha);
id!(Sha256, sha256);

const GITHUB_HOSTED: &[&str] = &[
    "ubuntu-26.04",
    "ubuntu-26.04-arm",
    "ubuntu-slim",
    "macos-latest",
    "macos-latest-large",
    "macos-26",
    "macos-26-xlarge",
    "macos-26-intel",
    "macos-26-large",
    "macos-15",
    "macos-15-xlarge",
    "macos-15-intel",
    "macos-15-large",
    "macos-14",
    "windows-latest",
    "windows-2025",
    "windows-2025-vs2026",
    "windows-2022",
    "windows-11-arm",
    "windows-11-vs2026-arm",
];

/// True when `label` is spelled exactly like a GitHub-hosted runner label.
///
/// The spelling is never proof that a runner is hosted: a self-hosted runner can be
/// registered under any name. A runner is open to fork pull requests only when
/// `hosted = true` is declared for it. This function serves two other purposes: the
/// generator refuses an undeclared runner whose label looks GitHub-hosted, so that a
/// repository must say which it is, and it checks that `fork_runner` names a GitHub
/// label. See "Fork pull requests" in `generator/CONFIG.md`.
#[must_use]
pub fn looks_github_hosted(label: &str) -> bool {
    let label = label.to_ascii_lowercase();
    GITHUB_HOSTED.contains(&label.as_str()) || LEGACY_HOSTED_LABELS.contains(&label.as_str())
}

#[must_use]
pub fn names_known_github_runner(label: &str) -> bool {
    let lower = label.to_ascii_lowercase();
    let sized = lower
        .strip_suffix("-large")
        .or_else(|| lower.strip_suffix("-xlarge"));
    let version = |text: &str| text == "latest" || text.bytes().all(|byte| byte.is_ascii_digit());
    let larger_macos = sized
        .and_then(|name| name.strip_prefix("macos-"))
        .is_some_and(version);
    let xcode = sized
        .unwrap_or(&lower)
        .strip_prefix("xcode-")
        .is_some_and(version);
    larger_macos
        || xcode
        || looks_github_hosted(label)
        || core_count_base(&lower).is_some_and(looks_github_hosted)
}

fn core_count_base(lower: &str) -> Option<&str> {
    let rest = lower
        .strip_suffix("-cores")
        .or_else(|| lower.strip_suffix("core"))?;
    let (base, count) = rest.rsplit_once('-')?;
    (!count.is_empty() && count.bytes().all(|byte| byte.is_ascii_digit())).then_some(base)
}

impl RunnerLabel {
    #[must_use]
    pub const fn fallback(runners: ReleaseRunners, arch: RunnerArch) -> Self {
        Self(Cow::Borrowed(runners.fallback(arch)))
    }
}

impl RepoPath {
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        self.0
            .rsplit_once('/')
            .map(|(parent, _)| Self(Cow::Owned(parent.to_owned())))
    }

    #[must_use]
    pub fn child(&self, tail: &str) -> Self {
        Self(Cow::Owned(format!("{}/{tail}", self.0)))
    }

    #[must_use]
    pub fn sibling(&self, name: &Self) -> Self {
        match self.parent() {
            Some(parent) => Self(Cow::Owned(format!("{parent}/{name}"))),
            None => name.clone(),
        }
    }
}

impl JobId {
    #[must_use]
    pub fn suffixed(&self, suffix: &str) -> Self {
        let suffix: String = suffix
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        Self(Cow::Owned(format!("{}-{suffix}", self.0)))
    }
}

impl RootSlug {
    #[must_use]
    pub fn of(manifest: &RepoPath) -> Self {
        match manifest.parent() {
            None => Self::from_static("root"),
            Some(directory) => Self(Cow::Owned(
                directory
                    .as_str()
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() {
                            c.to_ascii_lowercase()
                        } else {
                            '_'
                        }
                    })
                    .collect(),
            )),
        }
    }
}

impl PathGlob {
    #[must_use]
    pub fn matches(&self, path: &RepoPath) -> bool {
        let pattern: Vec<&str> = self.as_str().split('/').collect();
        let segments: Vec<&str> = path.as_str().split('/').collect();
        reachable(&pattern, &segments)[1..]
            .iter()
            .any(|reached| *reached)
    }
}

fn reachable(pattern: &[&str], path: &[&str]) -> Vec<bool> {
    let mut row = vec![false; path.len() + 1];
    row[0] = true;
    for segment in pattern {
        let mut next = vec![false; path.len() + 1];
        if *segment == "**" {
            let mut any = false;
            for (reached, slot) in row.iter().zip(next.iter_mut()) {
                any |= *reached;
                *slot = any;
            }
        } else {
            for (index, text) in path.iter().enumerate() {
                next[index + 1] = row[index] && wildcard(segment, text);
            }
        }
        row = next;
    }
    row
}

fn wildcard(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else {
        return rest.is_empty();
    };
    for part in parts {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

const FIRST_TOOLS_TAG: (u64, u64, u64) = (0, 1, 85);

impl HelperVersion {
    #[must_use]
    pub fn series(&self) -> Option<(u64, u64)> {
        let mut parts = self.0.split('.');
        Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
    }

    #[must_use]
    pub fn release_tag(&self) -> String {
        let prefix = if self.at_least(FIRST_TOOLS_TAG) {
            "tools-v"
        } else {
            "rust-ci-v"
        };
        format!("{prefix}{}", self.0)
    }

    #[must_use]
    pub fn at_least(&self, minimum: (u64, u64, u64)) -> bool {
        let mut parts = self.0.split('.').map(|part| part.parse::<u64>().ok());
        match (
            parts.next().flatten(),
            parts.next().flatten(),
            parts.next().flatten(),
        ) {
            (Some(major), Some(minor), Some(patch)) => (major, minor, patch) >= minimum,
            _ => false,
        }
    }
}

const fn text(value: &[u8]) -> bool {
    let mut index = 0;
    while index < value.len() {
        if value[index] < 0x20 || value[index] == 0x7f {
            return false;
        }
        index += 1;
    }
    !value.is_empty()
}

const fn runner_label(value: &[u8]) -> bool {
    text(value) && !refused(value)
}

const fn identifier(value: &[u8]) -> bool {
    if value.is_empty() || value[0].is_ascii_digit() || value[0] == b'-' {
        return false;
    }
    let mut index = 0;
    while index < value.len() {
        let byte = value[index];
        if !(byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-') {
            return false;
        }
        index += 1;
    }
    true
}

const fn slug(value: &[u8]) -> bool {
    if value.is_empty() {
        return false;
    }
    let mut index = 0;
    while index < value.len() {
        let byte = value[index];
        if !(byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_') {
            return false;
        }
        index += 1;
    }
    true
}

const fn repo_path(value: &[u8]) -> bool {
    if !text(value) {
        return false;
    }
    let mut start = 0;
    let mut index = 0;
    while index <= value.len() {
        if index == value.len() || value[index] == b'/' {
            let length = index - start;
            if length == 0
                || (length == 1 && value[start] == b'.')
                || (length == 2 && value[start] == b'.' && value[start + 1] == b'.')
            {
                return false;
            }
            start = index + 1;
        } else if value[index] == b'\\' {
            return false;
        }
        index += 1;
    }
    true
}

const fn version(value: &[u8]) -> bool {
    if value.is_empty() {
        return false;
    }
    let mut index = 0;
    while index < value.len() {
        let byte = value[index];
        if !(byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-' || byte == b'+') {
            return false;
        }
        index += 1;
    }
    true
}

const fn commit_sha(value: &[u8]) -> bool {
    lowercase_hex(value, 40)
}

const fn sha256(value: &[u8]) -> bool {
    lowercase_hex(value, 64)
}

const fn lowercase_hex(value: &[u8], length: usize) -> bool {
    if value.len() != length {
        return false;
    }
    let mut index = 0;
    while index < value.len() {
        let byte = value[index];
        if !(byte.is_ascii_digit() || (byte >= b'a' && byte <= b'f')) {
            return false;
        }
        index += 1;
    }
    true
}
