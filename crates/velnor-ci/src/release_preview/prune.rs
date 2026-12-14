// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde::Deserialize;
use velnor_release::PREVIEW_TAG_PREFIX;

use super::{
    PREVIEW_GRACE_SECONDS, PinSource, PreviewApi, PreviewRelease, list_releases, lookup_tag_commit,
    preview_commit,
};
use crate::error::CiError;
use crate::github::{GitHub, Repo, parse, tag_ref_path};
use crate::release::PlainName;
use crate::time::parse_utc;

#[derive(Debug, Deserialize)]
struct ApiGitRef {
    #[serde(rename = "ref")]
    name: String,
}

struct ExpiredCandidate {
    id: u64,
    tag: String,
}

pub fn prune_previews(
    github: &dyn PreviewApi,
    repo: &Repo,
    keep: u8,
    keep_tags: &BTreeSet<String>,
    pins: &dyn PinSource,
    now: i64,
) -> Result<String, CiError> {
    if keep == 0 {
        return Err(CiError::new("keep must be at least 1"));
    }
    let preview_refs = list_preview_refs(github, repo)?;
    let initial_releases = list_releases(github, repo)?;
    let expired = expired_previews(&initial_releases, keep, keep_tags, now);
    let initial_pins = pins.pins()?;
    let mut lines = Vec::new();
    let mut deleted = 0usize;
    for candidate in expired {
        if initial_pins.contains(&candidate.tag) {
            lines.push(format!("skip tag {}: the tap references it", candidate.tag));
            continue;
        }
        prune_expired_one(
            github,
            repo,
            &candidate,
            keep,
            keep_tags,
            pins,
            now,
            &mut lines,
            &mut deleted,
        )?;
    }
    let claimed_tags: BTreeSet<&str> = initial_releases
        .iter()
        .map(|release| release.tag_name.as_str())
        .collect();
    for tag in preview_refs {
        if claimed_tags.contains(tag.as_str()) || keep_tags.contains(&tag) {
            continue;
        }
        if initial_pins.contains(&tag) {
            lines.push(format!("skip tag {tag}: the tap references it"));
            continue;
        }
        prune_orphan_one(github, repo, &tag, pins, &mut lines, &mut deleted)?;
    }
    if deleted == 0 {
        lines.push("nothing to prune".to_owned());
    }
    Ok(lines.join("\n") + "\n")
}

#[expect(clippy::too_many_arguments, reason = "internal prune step helper")]
fn prune_expired_one(
    github: &dyn PreviewApi,
    repo: &Repo,
    candidate: &ExpiredCandidate,
    keep: u8,
    keep_tags: &BTreeSet<String>,
    pins: &dyn PinSource,
    now: i64,
    lines: &mut Vec<String>,
    deleted: &mut usize,
) -> Result<(), CiError> {
    let tag = &candidate.tag;
    let fresh_releases = list_releases(github, repo)?;
    let still_expired = expired_previews(&fresh_releases, keep, keep_tags, now)
        .iter()
        .any(|item| item.id == candidate.id && item.tag == *tag);
    if !still_expired {
        lines.push(format!("skip release {tag}: it is no longer expired"));
        return Ok(());
    }
    if pins.pins()?.contains(tag) {
        lines.push(format!("skip tag {tag}: the tap references it"));
        return Ok(());
    }
    let tag_name = PlainName::tag(tag)?;
    let resolved = lookup_tag_commit(github, repo, &tag_name)?;
    if let Some(found) = &resolved
        && preview_commit(tag) != Some(found.as_str())
    {
        lines.push(format!("skip tag {tag}: it is on {found}"));
        return Ok(());
    }
    github.delete(&format!("/repos/{repo}/releases/{}", candidate.id))?;
    lines.push(format!("deleted release {tag}"));
    *deleted += 1;
    if resolved.is_none() {
        return Ok(());
    }
    let post_delete_releases = list_releases(github, repo)?;
    if let Some(survivor) = post_delete_releases
        .iter()
        .find(|release| release.id != candidate.id && release.tag_name == *tag)
    {
        lines.push(format!(
            "skip tag {tag}: release {} still names it",
            survivor.id
        ));
        return Ok(());
    }
    if pins.pins()?.contains(tag) {
        lines.push(format!("skip tag {tag}: the tap references it"));
        return Ok(());
    }
    delete_verified_tag(github, repo, tag)?;
    lines.push(format!("deleted tag {tag}"));
    *deleted += 1;
    Ok(())
}

fn prune_orphan_one(
    github: &dyn PreviewApi,
    repo: &Repo,
    tag: &str,
    pins: &dyn PinSource,
    lines: &mut Vec<String>,
    deleted: &mut usize,
) -> Result<(), CiError> {
    if pins.pins()?.contains(tag) {
        lines.push(format!("skip tag {tag}: the tap references it"));
        return Ok(());
    }
    let tag_name = PlainName::tag(tag)?;
    let Some(found) = lookup_tag_commit(github, repo, &tag_name)? else {
        return Ok(());
    };
    if preview_commit(tag) != Some(found.as_str()) {
        lines.push(format!("skip tag {tag}: it is on {found}"));
        return Ok(());
    }
    let fresh_releases = list_releases(github, repo)?;
    if let Some(claimer) = fresh_releases
        .iter()
        .find(|release| release.tag_name == tag)
    {
        lines.push(format!(
            "skip tag {tag}: release {} still names it",
            claimer.id
        ));
        return Ok(());
    }
    if pins.pins()?.contains(tag) {
        lines.push(format!("skip tag {tag}: the tap references it"));
        return Ok(());
    }
    delete_verified_tag(github, repo, tag)?;
    lines.push(format!("deleted tag {tag}"));
    *deleted += 1;
    Ok(())
}

fn list_preview_refs(github: &dyn GitHub, repo: &Repo) -> Result<BTreeSet<String>, CiError> {
    let refs: Vec<ApiGitRef> = parse(
        &github.get(&format!(
            "/repos/{repo}/git/matching-refs/tags/{PREVIEW_TAG_PREFIX}"
        ))?,
        "preview tag refs",
    )?;
    Ok(refs
        .into_iter()
        .filter_map(|item| item.name.strip_prefix("refs/tags/").map(str::to_owned))
        .filter(|tag| preview_commit(tag).is_some())
        .collect())
}

fn expired_previews(
    releases: &[PreviewRelease],
    keep: u8,
    keep_tags: &BTreeSet<String>,
    now: i64,
) -> Vec<ExpiredCandidate> {
    let mut previews: Vec<&PreviewRelease> = releases
        .iter()
        .filter(|release| {
            !release.draft && release.prerelease && preview_commit(&release.tag_name).is_some()
        })
        .collect();
    previews.sort_by(|left, right| {
        let left_ts = parse_utc(&left.created_at);
        let right_ts = parse_utc(&right.created_at);
        right_ts
            .cmp(&left_ts)
            .then_with(|| right.created_at.cmp(&left.created_at))
            .then_with(|| right.tag_name.cmp(&left.tag_name))
    });
    previews
        .into_iter()
        .skip(usize::from(keep))
        .filter(|release| !keep_tags.contains(&release.tag_name))
        .filter(|release| is_older_than_grace(release.published_at.as_deref(), now))
        .map(|release| ExpiredCandidate {
            id: release.id,
            tag: release.tag_name.clone(),
        })
        .collect()
}

fn is_older_than_grace(published_at: Option<&str>, now: i64) -> bool {
    let Some(published) = published_at.and_then(parse_utc) else {
        return false;
    };
    now.checked_sub(published)
        .is_some_and(|age| age > PREVIEW_GRACE_SECONDS)
}

fn delete_verified_tag(github: &dyn PreviewApi, repo: &Repo, tag: &str) -> Result<(), CiError> {
    match github.delete(&format!("/repos/{repo}/git/refs/tags/{tag}")) {
        Ok(()) => Ok(()),
        Err(delete_err) => {
            if delete_err.is_missing() {
                return Ok(());
            }
            match github.get(&tag_ref_path(repo, tag)) {
                Err(probe_err) if probe_err.is_missing() => Ok(()),
                _ => Err(delete_err),
            }
        }
    }
}
