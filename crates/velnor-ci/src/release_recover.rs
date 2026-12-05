// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use crate::error::CiError;
use crate::github::{GitHub, Repo, parse, release_by_tag_path, tag_ref_path};
use crate::publish::{ApiRelease, author, made_by, pages};
use crate::release::{PlainName, output_name};
use crate::release_commit::tag_on_verified;
use crate::release_family::GitHubPost;
use crate::release_notes::{ReleaseDraft, Underivable};

const PAGE: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftListing {
    Complete,
    Partial,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expected {
    pub tag: String,
    pub lead: bool,
    pub draft: Result<ReleaseDraft, Underivable>,
}

#[derive(Clone, Copy)]
pub struct Recovery<'a> {
    pub github: &'a dyn GitHub,
    pub drafts: &'a dyn GitHubPost,
    pub listing: DraftListing,
    pub repo: &'a Repo,
    pub app: &'a PlainName,
    pub verified: &'a str,
}

impl std::fmt::Debug for Recovery<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recovery")
            .field("listing", &self.listing)
            .field("repo", &self.repo)
            .field("app", &self.app)
            .field("verified", &self.verified)
            .finish_non_exhaustive()
    }
}

enum Verdict {
    Skip,
    Record,
    Create,
}

impl Recovery<'_> {
    pub fn recover(
        &self,
        expected: &BTreeMap<String, Expected>,
        recorded: &BTreeMap<PlainName, PlainName>,
    ) -> Result<BTreeMap<PlainName, PlainName>, CiError> {
        let (repo, bot) = (self.repo, format!("{}[bot]", self.app));
        let mut releases: Option<Vec<ApiRelease>> = None;
        let mut found = BTreeMap::new();
        let mut order: Vec<_> = expected.iter().collect();
        order.sort_by_key(|(_, wanted)| !wanted.lead);
        for (package, wanted) in order {
            let (package, tag) = (output_name(package)?, PlainName::tag(&wanted.tag)?);
            if recorded.contains_key(&package) || recorded.values().any(|other| *other == tag) {
                continue;
            }
            if absent(self.github, &tag_ref_path(repo, tag.as_str()))?
                || published(self.github, repo, &tag)?
            {
                continue;
            }
            if releases.is_none() {
                releases = Some(pages(self.drafts, "releases", |page| {
                    format!("/repos/{repo}/releases?per_page={PAGE}&page={page}")
                })?);
            }
            let all = releases.get_or_insert_default();
            let tagged: Vec<&ApiRelease> = all
                .iter()
                .filter(|release| release.tag_name == tag.as_str())
                .collect();
            match self.judge(&tagged, &tag, &bot)? {
                Verdict::Skip => {}
                Verdict::Record => {
                    found.insert(package, tag);
                }
                Verdict::Create => {
                    tag_on_verified(self.github, repo, &tag, self.verified)?;
                    all.push(self.create(&tag, &bot, &wanted.draft)?);
                    found.insert(package, tag);
                }
            }
        }
        Ok(found)
    }

    fn judge(
        &self,
        tagged: &[&ApiRelease],
        tag: &PlainName,
        bot: &str,
    ) -> Result<Verdict, CiError> {
        match tagged {
            [] if self.listing == DraftListing::Complete => Ok(Verdict::Create),
            [] => Ok(Verdict::Skip),
            [only] if !only.draft => Ok(Verdict::Skip),
            [only] if made_by(only, bot) => Ok(Verdict::Record),
            [only] => Err(CiError::new(format!(
                "draft release {tag} ({}) was created by {}, not by {bot}",
                only.id,
                author(only)
            ))),
            many => {
                let listed: Vec<String> = many
                    .iter()
                    .map(|release| format!("{} by {}", release.id, author(release)))
                    .collect();
                Err(CiError::new(format!(
                    "{} draft releases have the tag {tag} ({}); only one, created by {bot}, may",
                    many.len(),
                    listed.join(", ")
                )))
            }
        }
    }

    fn create(
        &self,
        tag: &PlainName,
        bot: &str,
        draft: &Result<ReleaseDraft, Underivable>,
    ) -> Result<ApiRelease, CiError> {
        let repo = self.repo;
        let draft = draft.as_ref().map_err(|cannot| {
            let flag = if cannot.prerelease { " --prerelease" } else { "" };
            CiError::new(format!(
                "tag {tag} exists but has no published release and the release listing shows no draft for it, and its draft cannot be created: {}; create it with the token of {bot} (GH_TOKEN=<token> gh release create {tag} --draft{flag} --title {tag} --notes-file <file>), or check that token if a draft exists, because GitHub lists drafts only to a token with push access",
                cannot.reason
            ))
        })?;
        let request = serde_json::json!({
            "tag_name": tag.as_str(),
            "target_commitish": self.verified,
            "name": tag.as_str(),
            "body": draft.body,
            "draft": true,
            "prerelease": draft.prerelease,
        });
        let created: ApiRelease = parse(
            &self
                .drafts
                .post(&format!("/repos/{repo}/releases"), &request.to_string())?,
            "created release",
        )?;
        if created.draft && created.tag_name == tag.as_str() && made_by(&created, bot) {
            Ok(created)
        } else {
            Err(CiError::new(format!(
                "GitHub did not create a draft release {tag} by {bot}: it answered release {} ({}) by {}",
                created.id,
                if created.draft { "draft" } else { "published" },
                author(&created)
            )))
        }
    }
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
