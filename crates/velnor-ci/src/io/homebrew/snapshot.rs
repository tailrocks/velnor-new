// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::CiError;
use crate::homebrew_verify::{Change, Tree, parse_changes};

const BASE: &str = "HEAD^1";
const MERGE_PARENT: &str = "HEAD^2";
const LISTING_LIMIT: usize = 64 << 20;

fn matches_sha(actual: &str, expected: &str) -> bool {
    let actual = actual.to_ascii_lowercase();
    let expected = expected.to_ascii_lowercase();
    (expected.len() == 40 || expected.len() == 64)
        && expected.bytes().all(|byte| byte.is_ascii_hexdigit())
        && actual == expected
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Base,
    Head,
}

impl Side {
    fn revision(self, snapshot: &Snapshot) -> &str {
        match self {
            Self::Base => &snapshot.base,
            Self::Head => &snapshot.head,
        }
    }

    pub(super) fn describe(self) -> &'static str {
        match self {
            Self::Base => "at the base of the pull request",
            Self::Head => "in the pull request",
        }
    }
}

pub(super) struct Snapshot {
    root: PathBuf,
    base: String,
    head: String,
}

impl Snapshot {
    pub(super) fn open(root: &Path, (base, head): (&str, &str)) -> Result<Self, CiError> {
        let snapshot = Self {
            root: root.to_path_buf(),
            base: base.to_owned(),
            head: head.to_owned(),
        };
        snapshot
            .git(&["rev-parse", "--verify", "--quiet", MERGE_PARENT])
            .map_err(|_| CiError::new("the checkout is not a pull request merge commit"))?;
        for (revision, expected, side) in [(BASE, base, "base"), (MERGE_PARENT, head, "head")] {
            let actual = snapshot.git(&["rev-parse", "--verify", "--quiet", revision])?;
            let actual = String::from_utf8_lossy(&actual).trim().to_owned();
            if !matches_sha(&actual, expected) {
                return Err(CiError::new(format!(
                    "pull request {side} SHA does not match the checkout {revision}"
                )));
            }
        }
        Ok(snapshot)
    }

    fn git(&self, args: &[&str]) -> Result<Vec<u8>, CiError> {
        let output = Command::new("git")
            .args(["-c", "core.hooksPath=/dev/null", "-C"])
            .arg(&self.root)
            .args(args)
            .env_remove("GITHUB_TOKEN")
            .env_remove("GH_TOKEN")
            .output()
            .map_err(|error| CiError::new(format!("cannot run git: {error}")))?;
        if !output.status.success() {
            return Err(CiError::new(format!(
                "git {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(output.stdout)
    }

    fn listing(&self, args: &[&str]) -> Result<Vec<u8>, CiError> {
        let bytes = self.git(args)?;
        if bytes.len() > LISTING_LIMIT {
            return Err(CiError::new(format!(
                "git {} printed more than {LISTING_LIMIT} bytes",
                args.join(" ")
            )));
        }
        Ok(bytes)
    }

    pub(super) fn changes(&self) -> Result<Vec<Change>, CiError> {
        let revisions = format!("{}...{}", self.base, self.head);
        let bytes = self.listing(&[
            "diff",
            "--name-status",
            "-z",
            "--no-renames",
            "--ignore-submodules=none",
            &revisions,
            "--",
        ])?;
        parse_changes(&bytes).map_err(|error| CiError::new(error.to_string()))
    }

    pub(super) fn tree(&self) -> Result<Tree, CiError> {
        let bytes = self.listing(&["ls-tree", "-r", "-z", &self.head])?;
        Tree::parse(&bytes).map_err(|error| CiError::new(error.to_string()))
    }

    pub(super) fn show(
        &self,
        side: Side,
        path: &str,
        limit: u64,
    ) -> Result<Option<Vec<u8>>, CiError> {
        let revision = side.revision(self);
        let entry = self.git(&["ls-tree", "-z", revision, "--", path])?;
        if entry.is_empty() {
            return Ok(None);
        }
        let mode = entry
            .split(|byte| *byte == b'\t')
            .next()
            .and_then(|header| header.split(|byte| *byte == b' ').next())
            .unwrap_or_default();
        if mode != b"100644" && mode != b"100755" {
            return Err(CiError::new(format!(
                "{path} has unsupported Git mode {} {}",
                String::from_utf8_lossy(mode),
                side.describe()
            )));
        }
        let object = format!("{revision}:{path}");
        let printed = self.git(&["cat-file", "-s", &object])?;
        let length: u64 = String::from_utf8_lossy(&printed)
            .trim()
            .parse()
            .map_err(|_| CiError::new(format!("git printed no size for {object}")))?;
        if length > limit {
            return Err(CiError::new(format!(
                "{path} is larger than {limit} bytes {}",
                side.describe()
            )));
        }
        self.git(&["show", &object]).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::matches_sha;

    #[test]
    fn accepts_an_uppercase_matching_sha() {
        let actual = "a".repeat(40);
        let expected = "A".repeat(40);
        assert!(matches_sha(&actual, &expected));
    }

    #[test]
    fn refuses_a_non_hex_sha() {
        let actual = "a".repeat(40);
        let expected = format!("{}g", "a".repeat(39));
        assert!(!matches_sha(&actual, &expected));
    }
}
