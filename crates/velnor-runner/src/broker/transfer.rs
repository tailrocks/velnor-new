// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::path::Path;

use anyhow::{Result, bail};

use super::facts::TrustedFacts;
use super::git::{git, git_args, has_tree, update};
use super::repair::refs;

#[derive(Clone, Copy)]
pub(super) enum Transfer {
    Incremental,
    Refetch,
}

pub(super) async fn prune_job_refs(mirror: &Path, facts: &TrustedFacts) -> Result<()> {
    let mut keep = vec![facts.git_ref()];
    let mut commands = String::new();
    if let Some((_, destination)) = facts
        .sha_refspec()
        .as_deref()
        .and_then(|spec| spec.rsplit_once(':'))
    {
        keep.push(destination.to_owned());
        let sha = facts.sha.as_str();
        if has_tree(mirror, sha).await {
            commands.push_str("update ");
            commands.push_str(destination);
            commands.push(' ');
            commands.push_str(sha);
            commands.push('\n');
        }
    }
    for (_, name) in refs(mirror).await? {
        if (name.starts_with("refs/pull/") || name.starts_with("refs/velnor/sha/"))
            && !keep.contains(&name)
        {
            commands.push_str("delete ");
            commands.push_str(&name);
            commands.push('\n');
        }
    }
    if commands.is_empty() {
        return Ok(());
    }
    let args = git_args(Some(mirror), &["update-ref", "--stdin", "--no-deref"]);
    let updated = update(&args, &commands).await?;
    if !updated.succeeded {
        bail!("git update-ref: {}", updated.stderr);
    }
    Ok(())
}

pub(super) async fn fetch_wanted(
    mirror: &Path,
    clone_url: &str,
    facts: &TrustedFacts,
    env: &[(OsString, OsString)],
    transfer: Transfer,
    all_refs: bool,
) -> Result<()> {
    let specs = facts.refspecs(all_refs);
    let mut fetched = fetch_refs(mirror, clone_url, specs, None, env, transfer).await;
    if all_refs && fetched.is_err() {
        return fetched;
    }
    if !has_tree(mirror, facts.sha.as_str()).await
        && let Some(spec) = facts.sha_refspec()
    {
        fetched = fetch_refs(mirror, clone_url, vec![spec], None, env, transfer).await;
    }
    fetched
}

pub(super) const TIP_FILE: &str = "velnor-negotiation-tip";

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
    let negotiation: Vec<String> = tip
        .into_iter()
        .flat_map(|id| {
            [
                format!("--negotiation-tip={id}"),
                "--negotiation-tip=refs/*".to_owned(),
            ]
        })
        .collect();
    let negotiation: Vec<&str> = negotiation.iter().map(String::as_str).collect();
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
