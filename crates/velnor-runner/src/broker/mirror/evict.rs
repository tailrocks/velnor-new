// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use uuid::Uuid;

use super::held::Held;
use super::lease;

fn sibling(mirror: &Path, suffix: &str) -> PathBuf {
    let mut path = mirror.as_os_str().to_owned();
    path.push(suffix);
    path.into()
}

pub(super) async fn evict(mirror: &Path, held: &Held) -> Result<bool> {
    let Some(exclusive) = lease::try_exclusive(mirror)? else {
        return Ok(false);
    };
    let trash = sibling(mirror, &format!(".trash-{}", Uuid::new_v4().simple()));
    let renamed = tokio::fs::rename(mirror, &trash).await;
    drop(exclusive);
    renamed.with_context(|| format!("move {} aside", mirror.display()))?;
    let _ = held.blocking(move || remove(&trash)).await;
    Ok(true)
}

fn remove(path: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(path)?.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

pub(super) async fn sweep_trash(mirror: &Path, held: &Held) {
    let mirror = mirror.to_owned();
    let _ = held
        .blocking(move || {
            let (Some(parent), Some(name)) = (mirror.parent(), mirror.file_name()) else {
                return;
            };
            let mut prefix = name.to_owned();
            prefix.push(".trash-");
            let Ok(listing) = std::fs::read_dir(parent) else {
                return;
            };
            for entry in listing.flatten() {
                if entry
                    .file_name()
                    .as_encoded_bytes()
                    .starts_with(prefix.as_encoded_bytes())
                {
                    let _ = remove(&entry.path());
                }
            }
        })
        .await;
}

pub(super) async fn mark_fresh(mirror: &Path, bytes: u64) {
    let _ = tokio::fs::write(sibling(mirror, ".fresh"), bytes.to_string()).await;
}

pub(super) async fn fresh_size(mirror: &Path) -> Option<u64> {
    let text = tokio::fs::read_to_string(sibling(mirror, ".fresh"))
        .await
        .ok()?;
    text.trim().parse().ok()
}

pub(super) async fn clear_fresh(mirror: &Path) {
    let _ = tokio::fs::remove_file(sibling(mirror, ".fresh")).await;
}
