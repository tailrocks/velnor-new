// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use velnor_release::{PreviewVersion, TapRepo};

use super::{ApiBranchHead, PAGE, PinSource, preview_commit};
use crate::error::CiError;
use crate::github::{ApiRepo, GitHub, Repo, branch_path, parse, repo_path};
use crate::publish::pages;
use crate::release_commit::full_sha;

const MAX_BLOB_BYTES: u64 = 1 << 20;
const MAX_PULL_LIST_ATTEMPTS: usize = 3;

pub struct TapPins<'a> {
    github: &'a dyn GitHub,
    source: Repo,
    tap: Repo,
}

impl fmt::Debug for TapPins<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TapPins")
            .field("source", &self.source)
            .field("tap", &self.tap)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct ApiTapPull {
    number: u64,
    head: ApiTapPullHead,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct ApiTapPullHead {
    sha: String,
}

#[derive(Debug, Deserialize)]
struct ApiTree {
    truncated: bool,
    tree: Vec<ApiTreeEntry>,
}

#[derive(Debug, Deserialize)]
struct ApiTreeEntry {
    path: String,
    mode: String,
    #[serde(rename = "type")]
    kind: String,
    sha: String,
}

#[derive(Debug, Deserialize)]
struct ApiBlob {
    encoding: String,
    size: u64,
    content: String,
}

impl<'a> TapPins<'a> {
    pub fn new(github: &'a dyn GitHub, source: Repo, tap: &TapRepo) -> Result<Self, CiError> {
        let tap = Repo::parse(&tap.to_string())?;
        Ok(Self {
            github,
            source,
            tap,
        })
    }
}

impl PinSource for TapPins<'_> {
    fn pins(&self) -> Result<BTreeSet<String>, CiError> {
        let default_branch = read_tap_default_branch(self.github, &self.tap)?;
        let pull_shas = list_stable_open_pulls(self.github, &self.tap)?;
        let snapshot_sha = read_tap_branch_tip(self.github, &self.tap, &default_branch)?;
        let mut pinned = BTreeSet::new();
        let mut blobs = BTreeMap::new();
        let mut seen_commits = BTreeSet::new();
        for sha in std::iter::once(snapshot_sha).chain(pull_shas) {
            if !seen_commits.insert(sha.clone()) {
                continue;
            }
            collect_tree_pins(
                self.github,
                &self.source,
                &self.tap,
                &sha,
                &mut blobs,
                &mut pinned,
            )?;
        }
        Ok(pinned)
    }
}

fn read_tap_default_branch(github: &dyn GitHub, tap: &Repo) -> Result<String, CiError> {
    github
        .get(&repo_path(tap))
        .and_then(|body| parse::<ApiRepo>(&body, "tap repository"))
        .ok()
        .map(|repo| repo.default_branch)
        .filter(|branch| !branch.is_empty())
        .ok_or_else(|| {
            CiError::new(format!(
                "the tap {tap} cannot be read with this token; no preview was pruned"
            ))
        })
}

fn list_stable_open_pulls(github: &dyn GitHub, tap: &Repo) -> Result<Vec<String>, CiError> {
    let mut previous: Option<Vec<(u64, String)>> = None;
    for _attempt in 0..MAX_PULL_LIST_ATTEMPTS {
        let pulls: Vec<ApiTapPull> = pages(github, "tap pull requests", |page| {
            format!(
                "/repos/{tap}/pulls?state=open&sort=created&direction=asc&per_page={PAGE}&page={page}"
            )
        })?;
        let current: Vec<(u64, String)> = pulls
            .into_iter()
            .map(|pull| {
                let sha = full_sha(
                    &format!("head of pull request #{}", pull.number),
                    &pull.head.sha,
                )?;
                Ok((pull.number, sha))
            })
            .collect::<Result<Vec<_>, CiError>>()?;
        if previous.as_ref() == Some(&current) {
            return Ok(current.into_iter().map(|(_, sha)| sha).collect());
        }
        previous = Some(current);
    }
    Err(CiError::new(format!(
        "the open pull requests of {tap} changed while they were listed; no preview was pruned"
    )))
}

fn read_tap_branch_tip(
    github: &dyn GitHub,
    tap: &Repo,
    default_branch: &str,
) -> Result<String, CiError> {
    let head: ApiBranchHead = parse(
        &github.get(&branch_path(tap, default_branch))?,
        "tap branch",
    )?;
    if head.name != default_branch {
        return Err(CiError::new(format!(
            "tap branch {default_branch:?} answered as {:?}",
            head.name
        )));
    }
    full_sha(
        &format!("head of tap branch {default_branch}"),
        &head.commit.sha,
    )
}

fn collect_tree_pins(
    github: &dyn GitHub,
    source: &Repo,
    tap: &Repo,
    commit_sha: &str,
    blobs: &mut BTreeMap<String, Vec<String>>,
    pinned: &mut BTreeSet<String>,
) -> Result<(), CiError> {
    let tree_err = || {
        CiError::new(format!(
            "the tap {tap} formula tree at {commit_sha} cannot be read completely; no preview was pruned"
        ))
    };
    let tree: ApiTree = github
        .get(&format!("/repos/{tap}/git/trees/{commit_sha}?recursive=1"))
        .and_then(|body| parse(&body, "tap tree"))
        .map_err(|_| tree_err())?;
    if tree.truncated {
        return Err(tree_err());
    }
    for entry in tree.tree {
        let is_managed = entry.kind == "blob"
            && (entry.path.starts_with("Formula/") || entry.path.starts_with("Casks/"))
            && std::path::Path::new(&entry.path)
                .extension()
                .is_some_and(|ext| ext == "rb")
            && matches!(entry.mode.as_str(), "100644" | "100755");
        if !is_managed {
            continue;
        }
        let blob_sha = full_sha("blob", &entry.sha).map_err(|_| tree_err())?;
        if let Some(cached) = blobs.get(&blob_sha) {
            pinned.extend(cached.iter().cloned());
            continue;
        }
        let text = read_formula_blob(github, tap, &blob_sha).map_err(|()| tree_err())?;
        let found = scan_formula_urls(source, &text);
        pinned.extend(found.iter().cloned());
        blobs.insert(blob_sha, found);
    }
    Ok(())
}

fn read_formula_blob(github: &dyn GitHub, tap: &Repo, blob_sha: &str) -> Result<String, ()> {
    let body = github
        .get(&format!("/repos/{tap}/git/blobs/{blob_sha}"))
        .map_err(|_| ())?;
    let blob: ApiBlob = parse(&body, "tap blob").map_err(|_| ())?;
    if blob.encoding != "base64" || blob.size > MAX_BLOB_BYTES {
        return Err(());
    }
    let compact: String = blob
        .content
        .chars()
        .filter(|ch| !matches!(ch, '\r' | '\n'))
        .collect();
    let bytes = STANDARD.decode(&compact).map_err(|_| ())?;
    if bytes.len() as u64 > MAX_BLOB_BYTES {
        return Err(());
    }
    String::from_utf8(bytes).map_err(|_| ())
}

fn preview_version_sha7(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let raw = line.trim_start().strip_prefix("version ")?.trim_start();
        let inner = raw.strip_prefix('"')?.split_once('"')?.0;
        let parsed = PreviewVersion::parse(inner).ok()?;
        Some(parsed.short_commit())
    })
}

fn scan_formula_urls(source: &Repo, text: &str) -> Vec<String> {
    let needle = format!("https://github.com/{source}/releases/download/").to_ascii_lowercase();
    let lower = text.to_ascii_lowercase();
    let sha7 = preview_version_sha7(text);
    let mut tags = Vec::new();
    for (start, _) in lower.match_indices(&needle) {
        let rest = &text[start + needle.len()..];
        let Some((tag, _)) = rest.split_once('/') else {
            continue;
        };
        if preview_commit(tag).is_some() {
            tags.push(tag.to_owned());
        } else if let Some(rest33) = tag.strip_prefix("preview-#{version[-7..]}")
            && let Some(short) = &sha7
        {
            let candidate = format!("preview-{short}{rest33}");
            if preview_commit(&candidate).is_some() {
                tags.push(candidate);
            }
        }
    }
    tags
}
