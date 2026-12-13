// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::Path;

use anyhow::{Context, Result, bail};

use super::{is_file, missing_tree, remove_entry, sound};
use crate::broker::facts::TrustedFacts;
use crate::broker::git::{git, git_args, has_tree, update};
use crate::broker::proto::Window;
use crate::broker::repair::{Scanned, patch_packed, quarantine_corrupt, refs, tag_ref};
use crate::broker::transfer::{Transfer, fetch_trusted, fetch_wanted};
use crate::broker::trusted::TrustedRef;

const STAGE: &str = "refetch.velnor";
const MAX_PATCHED: usize = 32;

pub(super) async fn adopt_packs(stage: &Path, mirror: &Path) -> Result<()> {
    let from = stage.join("objects/pack");
    let to = mirror.join("objects/pack");
    tokio::fs::create_dir_all(&to)
        .await
        .with_context(|| format!("create {}", to.display()))?;
    let mut entries = tokio::fs::read_dir(&from)
        .await
        .with_context(|| format!("read {}", from.display()))?;
    let mut stems = BTreeSet::new();
    let mut names = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(stem) = name.strip_suffix(".idx") {
            stems.insert(stem.to_owned());
        }
        names.push(name);
    }
    for stem in stems {
        let index = format!("{stem}.idx");
        if is_file(&to.join(&index)).await && is_file(&to.join(format!("{stem}.pack"))).await {
            continue;
        }
        let sidecars = names
            .iter()
            .filter(|name| name.starts_with(&format!("{stem}.")) && **name != index);
        for name in sidecars.chain([&index]) {
            remove_entry(&to.join(name)).await?;
            tokio::fs::rename(from.join(name), to.join(name))
                .await
                .with_context(|| format!("move {name} into {}", to.display()))?;
        }
    }
    Ok(())
}

async fn update_refs(mirror: &Path, script: &str) -> Result<()> {
    if script.is_empty() {
        return Ok(());
    }
    let args = git_args(Some(mirror), &["update-ref", "--stdin"]);
    let updated = update(&args, script).await?;
    if !updated.succeeded {
        bail!("git update-ref: {}", updated.stderr);
    }
    Ok(())
}

fn blocks_a_staged_ref(name: &str, fresh: &[(String, String)]) -> bool {
    fresh.iter().any(|(_, staged)| {
        staged.starts_with(&format!("{name}/")) || name.starts_with(&format!("{staged}/"))
    })
}

async fn adopt_refs(stage: &Path, mirror: &Path, tags_fetched: bool) -> Result<()> {
    let fresh = refs(stage).await?;
    let kept: BTreeSet<&str> = fresh.iter().map(|(_, name)| name.as_str()).collect();
    let mut deletions = String::new();
    for (_, name) in refs(mirror).await? {
        let retirable = name.starts_with("refs/heads/")
            || (name.starts_with("refs/tags/")
                && (tags_fetched || blocks_a_staged_ref(&name, &fresh)));
        if retirable && !kept.contains(name.as_str()) {
            deletions.extend(["delete ", &name, "\n"]);
        }
    }
    let mut updates = String::new();
    for (id, name) in &fresh {
        updates.extend(["update ", name, " ", id, "\n"]);
    }
    update_refs(mirror, &deletions).await?;
    update_refs(mirror, &updates).await
}

fn hinted(error: anyhow::Error) -> anyhow::Error {
    if format!("{error:#}").contains("unknown option") {
        error.context("repair the mirror with git fetch --refetch, which needs git 2.36 or newer")
    } else {
        error
    }
}

pub(in crate::broker) enum Refetch<'a> {
    Job {
        facts: &'a TrustedFacts,
        packed: &'a [String],
        all_refs: bool,
    },
    Pin(&'a TrustedRef),
}

async fn adopt(
    mirror: &Path,
    stage: &Path,
    clone_url: &str,
    what: &Refetch<'_>,
    env: &[(OsString, OsString)],
) -> Result<()> {
    let stage_arg = stage
        .to_str()
        .with_context(|| format!("path {} is not UTF-8", stage.display()))?;
    git(&git_args(None, &["init", "-q", "--bare", stage_arg]), &[]).await?;
    match what {
        Refetch::Job {
            facts,
            packed,
            all_refs,
        } => {
            let sha = facts.sha.as_str();
            fetch_wanted(stage, clone_url, facts, env, Transfer::Refetch, *all_refs)
                .await
                .map_err(hinted)?;
            if !has_tree(stage, sha).await {
                return Err(missing_tree(stage, sha, clone_url).await);
            }
            patch_packed(stage, mirror, packed).await?;
            adopt_packs(stage, mirror).await?;
            adopt_refs(stage, mirror, *all_refs).await
        }
        Refetch::Pin(trusted) => {
            fetch_trusted(stage, clone_url, trusted, env, Transfer::Refetch)
                .await
                .map_err(hinted)?;
            adopt_packs(stage, mirror).await
        }
    }
}

pub(in crate::broker) async fn refetch(
    mirror: &Path,
    clone_url: &str,
    what: Refetch<'_>,
    env: &[(OsString, OsString)],
) -> Result<()> {
    sound::clear(mirror).await?;
    let stage = mirror.join(STAGE);
    remove_entry(&stage).await?;
    let adopted = adopt(mirror, &stage, clone_url, &what, env).await;
    let cleared = remove_entry(&stage).await;
    adopted?;
    cleared
}

pub(in crate::broker) async fn refetch_job(
    mirror: &Path,
    clone_url: &str,
    facts: &TrustedFacts,
    window: Window,
    first: Scanned,
    all_refs: bool,
    env: &[(OsString, OsString)],
) -> Result<()> {
    let mut patched = BTreeSet::new();
    let mut progress = 0;
    let mut ids = first.packed;
    loop {
        patched.extend(ids.iter().cloned());
        let job = Refetch::Job {
            facts,
            packed: &ids,
            all_refs,
        };
        refetch(mirror, clone_url, job, env).await?;
        if ids.is_empty() {
            return Ok(());
        }
        let tag_ref = tag_ref(facts);
        let again =
            quarantine_corrupt(mirror, facts.sha.as_str(), window, tag_ref.as_deref()).await?;
        if let Some(id) = again.packed.iter().find(|id| patched.contains(*id)) {
            bail!("packed object {id} is still corrupt after its repair");
        }
        if again.packed.is_empty() {
            return Ok(());
        }
        if progress >= MAX_PATCHED {
            bail!("mirror pack repair exceeded {MAX_PATCHED} progress steps");
        }
        progress += 1;
        ids = again.packed;
    }
}

#[cfg(test)]
mod tests;
