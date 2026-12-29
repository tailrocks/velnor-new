// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use serde::Deserialize;
use velnor_release::PreviewVersion;

use super::{
    ApiBranchHead, AssetReader, Inspected, PreviewApi, PreviewRelease, PreviewState,
    VersionVerifier, list_releases, lookup_tag_commit, preview_tag,
};
use crate::error::CiError;
use crate::github::{ApiRepo, GitHub, Repo, branch_path, parse, repo_path};
use crate::publish::{author_text, made_by_author, pages};
use crate::release::PlainName;
use crate::release_commit::full_sha;

const GITHUB_ACTIONS_BOT: &str = "github-actions[bot]";
const DRAFT_LISTING_ATTEMPTS: u32 = 30;
const DRAFT_LISTING_PAUSE: Duration = Duration::from_secs(2);

#[derive(Debug, Deserialize)]
struct PreviewAsset {
    id: u64,
    name: String,
    state: String,
}

#[derive(Debug, Deserialize)]
struct ApiCreated {
    id: u64,
}

#[derive(Debug, Deserialize)]
struct ApiRef {
    #[serde(rename = "ref")]
    name: String,
}

pub fn inspect_preview(
    github: &dyn PreviewApi,
    assets: &dyn AssetReader,
    verifier: &dyn VersionVerifier,
    repo: &Repo,
    commit: &str,
    archives: &[String],
    expected: Option<&PreviewVersion>,
) -> Result<Inspected, CiError> {
    let tag = preview_tag(commit)?;
    let releases = list_releases(github, repo)?;
    let matching: Vec<PreviewRelease> = releases
        .into_iter()
        .filter(|release| release.tag_name == tag.as_str())
        .collect();
    let parsed_name = validate_matching(&tag, commit, &matching, expected)?;
    let default_branch = read_default_branch(github, repo)?;
    if let [release] = matching.as_slice()
        && !release.draft
    {
        let parsed_name = parsed_name
            .ok_or_else(|| CiError::new(format!("release {tag} is missing its version")))?;
        let raw_name = release.name.as_deref().unwrap_or("");
        verify_published_preview(
            github,
            assets,
            verifier,
            repo,
            &tag,
            release.id,
            raw_name,
            &parsed_name,
            &default_branch,
            commit,
            archives,
            expected,
        )?;
        return Ok(Inspected {
            tag,
            state: PreviewState::Published,
            has_draft: false,
        });
    }
    let tip = read_branch_tip(github, repo, &default_branch)?;
    if tip != commit {
        return Ok(Inspected {
            tag,
            state: PreviewState::Superseded,
            has_draft: false,
        });
    }
    Ok(Inspected {
        tag,
        state: PreviewState::Open,
        has_draft: matches!(matching.as_slice(), [release] if release.draft),
    })
}

pub fn open_preview(
    github: &dyn PreviewApi,
    assets: &dyn AssetReader,
    verifier: &dyn VersionVerifier,
    repo: &Repo,
    commit: &str,
    version: &PreviewVersion,
    archives: &[String],
) -> Result<Inspected, CiError> {
    let commit = full_sha("the commit", commit)?;
    if !version.is_of(&commit) {
        return Err(CiError::new(format!(
            "the version {version} is not of the commit {commit}"
        )));
    }
    let inspected = inspect_preview(
        github,
        assets,
        verifier,
        repo,
        &commit,
        archives,
        Some(version),
    )?;
    if inspected.state != PreviewState::Open {
        return Ok(inspected);
    }
    let tag_name = inspected.tag.as_str();
    if !tag_ref_exists(github, repo, tag_name)? {
        github.post(
            &format!("/repos/{repo}/git/refs"),
            &serde_json::json!({
                "ref": format!("refs/tags/{tag_name}"),
                "sha": commit,
            })
            .to_string(),
        )?;
    }
    let found = lookup_tag_commit(github, repo, &inspected.tag)?
        .ok_or_else(|| CiError::new(format!("tag {tag_name} disappeared after creation")))?;
    if found != commit {
        return Err(CiError::new(format!(
            "tag {tag_name} is on {found}, not on the commit {commit}"
        )));
    }
    if !inspected.has_draft {
        let created: ApiCreated = parse(
            &github.post(
                &format!("/repos/{repo}/releases"),
                &serde_json::json!({
                    "tag_name": tag_name,
                    "target_commitish": commit,
                    "name": version.to_string(),
                    "body": format!("Built from {commit}."),
                    "draft": true,
                    "prerelease": true,
                })
                .to_string(),
            )?,
            "created release",
        )?;
        if let Err(unlisted) = await_listed_draft(github, repo, &inspected.tag, created.id) {
            return Err(
                match github.delete(&format!("/repos/{repo}/releases/{}", created.id)) {
                    Ok(()) => unlisted,
                    Err(failed) => CiError::new(format!(
                        "{unlisted}; deleting draft {} failed too: {failed}",
                        created.id
                    )),
                },
            );
        }
    }
    Ok(inspected)
}

fn await_listed_draft(
    github: &dyn PreviewApi,
    repo: &Repo,
    tag: &PlainName,
    created_id: u64,
) -> Result<(), CiError> {
    for attempt in 1..=DRAFT_LISTING_ATTEMPTS {
        let listed = list_releases(github, repo)?
            .iter()
            .any(|release| release.id == created_id && release.draft);
        if listed {
            return Ok(());
        }
        if attempt < DRAFT_LISTING_ATTEMPTS {
            github.wait(DRAFT_LISTING_PAUSE);
        }
    }
    Err(CiError::new(format!(
        "the draft release {tag} ({created_id}) was created but the release listing did not show it after {DRAFT_LISTING_ATTEMPTS} attempts"
    )))
}

fn validate_matching(
    tag: &PlainName,
    commit: &str,
    matching: &[PreviewRelease],
    expected: Option<&PreviewVersion>,
) -> Result<Option<PreviewVersion>, CiError> {
    if matching.len() > 1 {
        return Err(CiError::new(format!(
            "{} releases have the tag {tag}",
            matching.len()
        )));
    }
    let [release] = matching else {
        return Ok(None);
    };
    let raw_name = release.name.as_deref().unwrap_or("");
    let parsed = PreviewVersion::parse(raw_name)
        .ok()
        .filter(|version| version.is_of(commit))
        .ok_or_else(|| {
            CiError::new(format!(
                "release {tag} is named {raw_name:?}, which is not a preview version of {commit}"
            ))
        })?;
    if !release.prerelease {
        return Err(CiError::new(format!("release {tag} is not a pre-release")));
    }
    if release.draft {
        if !made_by_author(release.author.as_ref(), GITHUB_ACTIONS_BOT) {
            return Err(CiError::new(format!(
                "draft release {tag} was created by {}, not by {GITHUB_ACTIONS_BOT}",
                author_text(release.author.as_ref())
            )));
        }
        if let Some(expected_version) = expected
            && &parsed != expected_version
        {
            return Err(CiError::new(format!(
                "draft release {tag} is named {parsed}, not {expected_version}; delete it"
            )));
        }
    }
    Ok(Some(parsed))
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal release verification helper"
)]
fn verify_published_preview(
    github: &dyn PreviewApi,
    assets: &dyn AssetReader,
    verifier: &dyn VersionVerifier,
    repo: &Repo,
    tag: &PlainName,
    release_id: u64,
    raw_name: &str,
    parsed_name: &PreviewVersion,
    default_branch: &str,
    commit: &str,
    archives: &[String],
    expected: Option<&PreviewVersion>,
) -> Result<(), CiError> {
    let found = lookup_tag_commit(github, repo, tag)?.ok_or_else(|| {
        CiError::new(format!(
            "release {tag} is published but its tag ref is missing"
        ))
    })?;
    if found != commit {
        return Err(CiError::new(format!(
            "tag {tag} is on {found}, not on the commit {commit}"
        )));
    }
    let version_id = required_version_asset_id(github, repo, tag, release_id, archives)?;
    let bytes = assets.read_version(repo, version_id)?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| CiError::new(format!("release {tag} VERSION asset is not UTF-8")))?;
    let line = text.strip_suffix('\n').unwrap_or(text);
    let asset_version = PreviewVersion::parse(line)
        .ok()
        .filter(|version| version.is_of(commit))
        .ok_or_else(|| {
            CiError::new(format!(
                "release {tag} VERSION asset is not a preview version of {commit}"
            ))
        })?;
    if &asset_version != parsed_name {
        return Err(CiError::new(format!(
            "release {tag} is named {raw_name:?} but its VERSION asset says {asset_version}"
        )));
    }
    if let Some(expected_version) = expected
        && &asset_version != expected_version
    {
        return Err(CiError::new(format!(
            "release {tag} VERSION asset says {asset_version}, not {expected_version}"
        )));
    }
    verifier
        .verify(repo, &bytes, default_branch, commit)
        .map_err(|detail| {
            CiError::new(format!(
                "release {tag}: the VERSION asset is not attested by the preview workflow: {detail}"
            ))
        })
}

fn required_version_asset_id(
    github: &dyn GitHub,
    repo: &Repo,
    tag: &PlainName,
    release_id: u64,
    archives: &[String],
) -> Result<u64, CiError> {
    let present: Vec<PreviewAsset> = pages(github, "release assets", |page| {
        format!("/repos/{repo}/releases/{release_id}/assets?per_page=100&page={page}")
    })?;
    let mut version_id = None;
    for name in archives
        .iter()
        .map(String::as_str)
        .chain(["SHA256SUMS", "COMMIT", "VERSION"])
    {
        let matching: Vec<&PreviewAsset> =
            present.iter().filter(|asset| asset.name == name).collect();
        match matching.as_slice() {
            [asset] if asset.state == "uploaded" => {
                if name == "VERSION" {
                    version_id = Some(asset.id);
                }
            }
            [] | [_] => {
                return Err(CiError::new(format!(
                    "release {tag} lacks the asset {name}"
                )));
            }
            _ => {
                return Err(CiError::new(format!(
                    "release {tag} holds the asset {name} twice"
                )));
            }
        }
    }
    version_id.ok_or_else(|| CiError::new(format!("release {tag} lacks the asset VERSION")))
}

fn read_default_branch(github: &dyn GitHub, repo: &Repo) -> Result<String, CiError> {
    let info: ApiRepo = parse(&github.get(&repo_path(repo))?, "repository")?;
    if info.default_branch.is_empty() {
        return Err(CiError::new(format!(
            "GET {} returned empty default_branch",
            repo_path(repo)
        )));
    }
    Ok(info.default_branch)
}

fn read_branch_tip(github: &dyn GitHub, repo: &Repo, branch: &str) -> Result<String, CiError> {
    let head: ApiBranchHead = parse(&github.get(&branch_path(repo, branch))?, "branch")?;
    if head.name != branch {
        return Err(CiError::new(format!(
            "branch {branch:?} answered as {:?}",
            head.name
        )));
    }
    full_sha(&format!("head of branch {branch}"), &head.commit.sha)
}

fn tag_ref_exists(github: &dyn GitHub, repo: &Repo, tag: &str) -> Result<bool, CiError> {
    let refs: Vec<ApiRef> = parse(
        &github.get(&format!("/repos/{repo}/git/matching-refs/tags/{tag}"))?,
        "matching tags",
    )?;
    Ok(refs
        .iter()
        .any(|found| found.name == format!("refs/tags/{tag}")))
}
