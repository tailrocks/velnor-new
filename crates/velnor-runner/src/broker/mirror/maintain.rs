// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use anyhow::Result;

use super::super::git::{git, git_args, output};
use super::MIRROR_QUOTA_BYTES;
use super::evict;
use super::held::Held;
use super::lease;

const LOOSE_OBJECTS: u64 = 6700;
const PACKS: u64 = 50;
const PRUNE_EXPIRY: &str = "1.day.ago";

#[derive(Clone, Copy)]
pub(in crate::broker) struct Limits {
    pub(in crate::broker) loose_objects: u64,
    pub(in crate::broker) packs: u64,
    pub(in crate::broker) quota_bytes: u64,
    pub(in crate::broker) prune_expiry: &'static str,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            loose_objects: LOOSE_OBJECTS,
            packs: PACKS,
            quota_bytes: MIRROR_QUOTA_BYTES,
            prune_expiry: PRUNE_EXPIRY,
        }
    }
}

struct Counts {
    loose: u64,
    packs: u64,
    kib: u64,
}

async fn counts(mirror: &Path) -> Option<Counts> {
    let args = git_args(Some(mirror), &["count-objects", "-v"]);
    let out = output(&args, None).await.ok()?;
    if !out.succeeded {
        return None;
    }
    let field = |name: &str| {
        out.stdout.lines().find_map(|line| {
            let (key, value) = line.split_once(": ")?;
            (key == name).then(|| value.trim().parse::<u64>().ok())?
        })
    };
    Some(Counts {
        loose: field("count")?,
        packs: field("packs")?,
        kib: field("size")?.saturating_add(field("size-pack")?),
    })
}

pub(super) enum Upkeep {
    Kept,
    Oversize(String),
    Evicted,
}

fn bytes(found: &Counts) -> u64 {
    found.kib.saturating_mul(1024)
}

pub(super) async fn mark_fresh(mirror: &Path) {
    if let Some(found) = counts(mirror).await {
        evict::mark_fresh(mirror, bytes(&found)).await;
    }
}

pub(super) async fn maintain(mirror: &Path, held: &Held, limits: Limits) -> Result<Upkeep> {
    let Some(mut found) = counts(mirror).await else {
        return Ok(Upkeep::Kept);
    };
    if found.loose > limits.loose_objects || found.packs > limits.packs {
        let prune = format!("--prune={}", limits.prune_expiry);
        let guard = lease::try_exclusive(mirror)?;
        let prune = if guard.is_some() {
            prune.as_str()
        } else {
            "--prune=never"
        };
        let args = git_args(Some(mirror), &["-c", "gc.auto=0", "gc", "--quiet", prune]);
        let _ = git(&args, &[]).await;
        drop(guard);
        if let Some(after) = counts(mirror).await {
            found = after;
        }
    }
    let size = bytes(&found);
    if size <= limits.quota_bytes {
        evict::clear_fresh(mirror).await;
        return Ok(Upkeep::Kept);
    }
    if evict::fresh_size(mirror)
        .await
        .is_some_and(|fresh| size <= fresh)
    {
        return Ok(Upkeep::Oversize(format!(
            "mirror {} holds {size} bytes, over its {} byte quota, and has not grown since its last fresh fetch; keeping it",
            mirror.display(),
            limits.quota_bytes
        )));
    }
    Ok(if evict::evict(mirror, held).await? {
        Upkeep::Evicted
    } else {
        Upkeep::Kept
    })
}
