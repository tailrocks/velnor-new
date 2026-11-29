// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::facts::{CommitId, TrustedFacts};
use super::git::{git, git_args, has_tree, output};
use super::trusted::TrustedRef;

#[derive(Clone, Copy)]
pub(super) enum Transfer {
    Incremental,
    Refetch,
}

pub(super) async fn fetch_wanted(
    mirror: &Path,
    clone_url: &str,
    facts: &TrustedFacts,
    env: &[(OsString, OsString)],
    transfer: Transfer,
) -> Result<()> {
    let mut fetched = fetch_refs(mirror, clone_url, facts.refspecs(), None, env, transfer).await;
    if !has_tree(mirror, facts.sha.as_str()).await
        && let Some(spec) = facts.sha_refspec()
    {
        fetched = fetch_refs(mirror, clone_url, vec![spec], None, env, transfer).await;
    }
    fetched
}

pub(super) async fn fetch_trusted(
    mirror: &Path,
    clone_url: &str,
    trusted: &TrustedRef,
    env: &[(OsString, OsString)],
    transfer: Transfer,
) -> Result<()> {
    let tip = match transfer {
        Transfer::Incremental => read_tip(mirror).await,
        Transfer::Refetch => None,
    };
    fetch_refs(
        mirror,
        clone_url,
        vec![trusted.remote().to_owned()],
        tip.as_deref(),
        env,
        transfer,
    )
    .await?;
    if matches!(transfer, Transfer::Incremental) {
        let _ = write_tip(mirror).await;
    }
    Ok(())
}

pub(super) const TIP_FILE: &str = "velnor-negotiation-tip";

fn tip_file(mirror: &Path) -> PathBuf {
    mirror.join(TIP_FILE)
}

async fn read_tip(mirror: &Path) -> Option<String> {
    let text = tokio::fs::read_to_string(tip_file(mirror)).await.ok()?;
    let id = CommitId::try_from(text.trim().to_owned()).ok()?;
    let spec = format!("{}^{{commit}}", id.as_str());
    let args = git_args(Some(mirror), &["cat-file", "-e", &spec]);
    git(&args, &[]).await.ok()?;
    Some(id.as_str().to_owned())
}

async fn write_tip(mirror: &Path) -> Result<()> {
    let args = git_args(
        Some(mirror),
        &["rev-parse", "--verify", "--quiet", "FETCH_HEAD^{commit}"],
    );
    let found = output(&args, None).await?;
    if !found.succeeded {
        return Ok(());
    }
    let id = CommitId::try_from(found.stdout.trim().to_owned())?;
    let staged = mirror.join(format!("{TIP_FILE}.tmp"));
    tokio::fs::write(&staged, format!("{}\n", id.as_str()))
        .await
        .with_context(|| format!("write {}", staged.display()))?;
    tokio::fs::rename(&staged, tip_file(mirror))
        .await
        .with_context(|| format!("replace {}", tip_file(mirror).display()))
}

async fn fetch_refs(
    mirror: &Path,
    clone_url: &str,
    specs: Vec<String>,
    tip: Option<&str>,
    env: &[(OsString, OsString)],
    transfer: Transfer,
) -> Result<()> {
    let (keep_pack, refetch): (&[&str], &[&str]) = match transfer {
        Transfer::Incremental => (&[], &[]),
        Transfer::Refetch => (&["-c", "fetch.unpackLimit=1"], &["--refetch"]),
    };
    let base = [
        "-c",
        "protocol.version=2",
        "-c",
        "gc.auto=0",
        "-c",
        "http.lowSpeedLimit=1",
        "-c",
        "http.lowSpeedTime=600",
    ];
    let fetch = [
        "fetch",
        "--no-auto-maintenance",
        "--prune",
        "--no-tags",
        "--quiet",
    ];
    let negotiation = tip.map(|id| format!("--negotiation-tip={id}"));
    let negotiation: Vec<&str> = negotiation.as_deref().into_iter().collect();
    let mut args = git_args(
        Some(mirror),
        &[
            &base[..],
            keep_pack,
            &fetch,
            refetch,
            &negotiation,
            &["--", clone_url],
        ]
        .concat(),
    );
    args.extend(specs);
    let fetched = git(&args, env).await;
    if fetched.is_err() {
        remove_partial_packs(mirror).await;
    }
    fetched
}

async fn remove_partial_packs(mirror: &Path) {
    let Ok(mut entries) = tokio::fs::read_dir(mirror.join("objects/pack")).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        let partial = ["tmp_pack_", "tmp_idx_"]
            .iter()
            .any(|prefix| name.to_string_lossy().starts_with(prefix));
        if partial && entry.file_type().await.is_ok_and(|kind| kind.is_file()) {
            let _ = tokio::fs::remove_file(entry.path()).await;
        }
    }
}
