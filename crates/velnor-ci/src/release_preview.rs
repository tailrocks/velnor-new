// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod inspect;
mod prune;
mod tap_pins;

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;

use serde::Deserialize;
use velnor_release::homebrew::Version;
use velnor_release::{PREVIEW_TAG_PREFIX, PreviewVersion, TagForm};

use crate::error::CiError;
use crate::github::{GitHub, GitHubWrite, Repo, parse, tag_object_path, tag_ref_path};
use crate::publish::{ApiAuthor, pages};
use crate::release::PlainName;
use crate::release_commit::full_sha;
use crate::release_family::{GitHubPost, version_of};

pub use inspect::{inspect_preview, open_preview};
pub use prune::prune_previews;
pub use tap_pins::TapPins;

pub const PREVIEW_GRACE_SECONDS: i64 = 86_400;
const PAGE: usize = 100;

pub trait PreviewApi: GitHubPost + GitHubWrite {}

impl<T: GitHubPost + GitHubWrite> PreviewApi for T {}

pub trait AssetReader {
    fn read_version(&self, repo: &Repo, asset_id: u64) -> Result<Vec<u8>, CiError>;
}

pub trait VersionVerifier {
    fn verify(
        &self,
        repo: &Repo,
        bytes: &[u8],
        default_branch: &str,
        commit: &str,
    ) -> Result<(), CiError>;
}

pub trait PinSource {
    fn pins(&self) -> Result<BTreeSet<String>, CiError>;
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct NoPins;

impl PinSource for NoPins {
    fn pins(&self) -> Result<BTreeSet<String>, CiError> {
        Ok(BTreeSet::new())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewState {
    Published,
    Open,
    Superseded,
}

impl fmt::Display for PreviewState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Published => "published",
            Self::Open => "open",
            Self::Superseded => "superseded",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inspected {
    pub tag: PlainName,
    pub state: PreviewState,
    has_draft: bool,
}

#[derive(Debug, Deserialize)]
struct PreviewRelease {
    id: u64,
    tag_name: String,
    name: Option<String>,
    draft: bool,
    prerelease: bool,
    created_at: String,
    published_at: Option<String>,
    author: Option<ApiAuthor>,
}

#[derive(Debug, Deserialize)]
struct ApiTarget {
    object: ApiObject,
}

#[derive(Debug, Deserialize)]
struct ApiObject {
    #[serde(rename = "type")]
    kind: String,
    sha: String,
}

#[derive(Debug, Deserialize)]
struct ApiBranchHead {
    name: String,
    commit: ApiBranchCommit,
}

#[derive(Debug, Deserialize)]
struct ApiBranchCommit {
    sha: String,
}

pub fn parse_preview_repo(text: &str) -> Result<Repo, String> {
    let err = || {
        format!(
            "repository {text:?} must be <owner>/<name> with an owner of letters, digits and - and a name of letters, digits, ., _ and -"
        )
    };
    let (owner, name) = text.split_once('/').ok_or_else(err)?;
    let owner_ok = !owner.is_empty()
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let name_ok = !name.is_empty()
        && !matches!(name, "." | "..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !owner_ok || !name_ok {
        return Err(err());
    }
    Repo::parse(text).map_err(|e| e.to_string())
}

pub fn preview_tag(commit: &str) -> Result<PlainName, CiError> {
    let commit = full_sha("the commit", commit)?;
    PlainName::tag(&format!("{PREVIEW_TAG_PREFIX}{commit}"))
}

#[must_use]
pub fn preview_commit(tag: &str) -> Option<&str> {
    TagForm::Preview.commit_of(tag)
}

#[must_use]
pub fn preview_attestation_argv(
    repo: &Repo,
    file: &Path,
    default_branch: &str,
    commit: &str,
) -> Vec<String> {
    vec![
        "attestation".to_owned(),
        "verify".to_owned(),
        file.to_string_lossy().into_owned(),
        "--repo".to_owned(),
        repo.to_string(),
        "--signer-workflow".to_owned(),
        format!("{repo}/.github/workflows/preview.yml"),
        "--source-ref".to_owned(),
        format!("refs/heads/{default_branch}"),
        "--source-digest".to_owned(),
        commit.to_owned(),
        "--signer-digest".to_owned(),
        commit.to_owned(),
        "--deny-self-hosted-runners".to_owned(),
    ]
}

#[must_use]
pub fn lines(inspected: &Inspected) -> String {
    format!("tag={}\nstate={}\n", inspected.tag, inspected.state)
}

pub fn lookup_tag_commit(
    github: &dyn GitHub,
    repo: &Repo,
    tag: &PlainName,
) -> Result<Option<String>, CiError> {
    let body = match github.get(&tag_ref_path(repo, tag.as_str())) {
        Ok(body) => body,
        Err(error) if error.is_missing() => return Ok(None),
        Err(error) => return Err(error),
    };
    let target: ApiTarget = parse(&body, "tag")?;
    let ApiObject { kind, sha } = target.object;
    let commit = match kind.as_str() {
        "commit" => full_sha(&format!("the commit of tag {tag}"), &sha)?,
        "tag" => {
            let sha = full_sha(&format!("the tag object of tag {tag}"), &sha)?;
            let inner: ApiTarget = parse(&github.get(&tag_object_path(repo, &sha))?, "tag object")?;
            match inner.object.kind.as_str() {
                "commit" => full_sha(&format!("the commit of tag {tag}"), &inner.object.sha)?,
                "tag" => {
                    return Err(CiError::new(format!(
                        "tag {tag} points at a tag that points at a tag, not at a commit"
                    )));
                }
                other => {
                    return Err(CiError::new(format!(
                        "tag {tag} names a {other}, not a commit"
                    )));
                }
            }
        }
        other => {
            return Err(CiError::new(format!(
                "tag {tag} names a {other}, not a commit"
            )));
        }
    };
    Ok(Some(commit))
}

pub fn preview_version(
    metadata: &[String],
    packages: &[String],
    count: u64,
    commit: &str,
) -> Result<PreviewVersion, CiError> {
    let cargo = version_of(metadata, packages)?;
    let base = Version::parse(&cargo).ok_or_else(|| {
        CiError::new(format!(
            "the version {cargo} of the family is not MAJOR.MINOR.PATCH, so a preview cannot add -preview.N"
        ))
    })?;
    PreviewVersion::new(base, count, commit).map_err(|error| CiError::new(error.to_string()))
}

fn list_releases(github: &dyn GitHub, repo: &Repo) -> Result<Vec<PreviewRelease>, CiError> {
    pages(github, "releases", |page| {
        format!("/repos/{repo}/releases?per_page={PAGE}&page={page}")
    })
}
