// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use crate::error::CiError;
use crate::github::{GitHub, Repo, parse, release_by_tag_path, tag_ref_path};
use crate::publish::{ApiRelease, author, made_by, pages};
use crate::release::{PlainName, output_name};
use crate::release_family::GitHubPost;
use crate::release_notes::ReleaseDraft;

const PAGE: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftListing {
    Complete,
    Partial,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expected {
    pub tag: String,
    pub draft: Result<ReleaseDraft, String>,
}

pub fn recover(
    github: &dyn GitHub,
    drafts: &dyn GitHubPost,
    listing: DraftListing,
    repo: &Repo,
    app: &PlainName,
    expected: &BTreeMap<String, Expected>,
    recorded: &BTreeMap<PlainName, PlainName>,
) -> Result<BTreeMap<PlainName, PlainName>, CiError> {
    let bot = format!("{app}[bot]");
    let mut releases: Option<Vec<ApiRelease>> = None;
    let mut found = BTreeMap::new();
    for (package, wanted) in expected {
        let (package, tag) = (output_name(package)?, PlainName::tag(&wanted.tag)?);
        if recorded.contains_key(&package) || recorded.values().any(|other| *other == tag) {
            continue;
        }
        if absent(github, &tag_ref_path(repo, tag.as_str()))? || published(github, repo, &tag)? {
            continue;
        }
        if releases.is_none() {
            releases = Some(pages(drafts, "releases", |page| {
                format!("/repos/{repo}/releases?per_page={PAGE}&page={page}")
            })?);
        }
        let tagged: Vec<&ApiRelease> = releases
            .iter()
            .flatten()
            .filter(|release| release.tag_name == tag.as_str())
            .collect();
        match tagged.as_slice() {
            [] if listing == DraftListing::Complete => {
                create(drafts, repo, &tag, &bot, &wanted.draft)?;
                found.insert(package, tag);
            }
            [] => {}
            [only] if !only.draft => {}
            [only] if only.draft && made_by(only, &bot) => {
                found.insert(package, tag);
            }
            [only] if only.draft => {
                return Err(CiError::new(format!(
                    "draft release {tag} ({}) was created by {}, not by {bot}",
                    only.id,
                    author(only)
                )));
            }
            many => {
                let listed: Vec<String> = many
                    .iter()
                    .map(|release| format!("{} by {}", release.id, author(release)))
                    .collect();
                return Err(CiError::new(format!(
                    "{} draft releases have the tag {tag} ({}); only one, created by {bot}, may",
                    many.len(),
                    listed.join(", ")
                )));
            }
        }
    }
    Ok(found)
}

fn absent(github: &dyn GitHub, path: &str) -> Result<bool, CiError> {
    match github.get(path) {
        Ok(_) => Ok(false),
        Err(error) if error.is_missing() => Ok(true),
        Err(error) => Err(error),
    }
}

fn published(github: &dyn GitHub, repo: &Repo, tag: &PlainName) -> Result<bool, CiError> {
    match github.get(&release_by_tag_path(repo, tag.as_str())) {
        Ok(body) => Ok(!parse::<ApiRelease>(&body, "release")?.draft),
        Err(error) if error.is_missing() => Ok(false),
        Err(error) => Err(error),
    }
}

fn create(
    drafts: &dyn GitHubPost,
    repo: &Repo,
    tag: &PlainName,
    bot: &str,
    draft: &Result<ReleaseDraft, String>,
) -> Result<(), CiError> {
    let draft = draft.as_ref().map_err(|reason| {
        CiError::new(format!(
            "tag {tag} exists but has no published release and the release listing shows no draft for it, and its draft cannot be created: {reason}; create it with the token of {bot} (GH_TOKEN=<token> gh release create {tag} --draft --title {tag} --notes-file <file>), or check that token if a draft exists, because GitHub lists drafts only to a token with push access"
        ))
    })?;
    let request = serde_json::json!({
        "tag_name": tag.as_str(),
        "name": tag.as_str(),
        "body": draft.body,
        "draft": true,
        "prerelease": draft.prerelease,
    });
    let created: ApiRelease = parse(
        &drafts.post(&format!("/repos/{repo}/releases"), &request.to_string())?,
        "created release",
    )?;
    if created.draft && created.tag_name == tag.as_str() && made_by(&created, bot) {
        Ok(())
    } else {
        Err(CiError::new(format!(
            "GitHub did not create a draft release {tag} by {bot}: it answered release {} ({}) by {}",
            created.id,
            if created.draft { "draft" } else { "published" },
            author(&created)
        )))
    }
}
