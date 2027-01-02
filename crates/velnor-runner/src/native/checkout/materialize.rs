// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use anyhow::{Context, Result, bail};

use super::super::depth::Depth;
use super::inputs::Options;
use crate::broker::{FailedStep, Lease, StoreWriter, TREE_PROBE, TrustedFacts, git_args};
use crate::exec::{ExecError, JobCancel, ProcessOutcome, StepContext, StepResult};

const SAFE_CONFIG: [(&str, &str); 6] = [
    ("core.fsmonitor", "false"),
    ("core.ignorestat", "false"),
    ("core.trustctime", "true"),
    ("gc.auto", "0"),
    ("maintenance.auto", "false"),
    ("fetch.writeCommitGraph", "false"),
];

pub(super) enum Materialized {
    Done,
    Ended(StepResult),
    CheckoutFailed(FailedStep),
}

pub(super) fn invalid(error: impl std::fmt::Display) -> ExecError {
    ExecError::Invalid(format!("{error:#}"))
}

pub(super) fn hold(lease: &std::sync::Mutex<Option<Lease>>, next: Option<Lease>) {
    *lease
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = next;
}

async fn git(
    ctx: &mut StepContext<'_>,
    git_dir: Option<&Path>,
    args: &[&str],
    quiet: bool,
) -> Result<ProcessOutcome, ExecError> {
    let args = git_args(git_dir, args);
    let dir = ctx.workspace.to_path_buf();
    ctx.run_isolated(("git", &args, &dir, &[]), quiet).await
}

async fn require(
    ctx: &mut StepContext<'_>,
    args: &[&str],
) -> Result<Option<StepResult>, ExecError> {
    match git(ctx, None, args, false).await? {
        ProcessOutcome::Succeeded => Ok(None),
        ProcessOutcome::Cancelled => Ok(Some(StepResult::Cancelled)),
        ProcessOutcome::Failed => Err(ExecError::Invalid(format!(
            "checkout: git {} failed",
            args.iter().find(|arg| !arg.starts_with('-')).unwrap_or(&"")
        ))),
    }
}

pub(super) async fn step(
    ctx: &mut StepContext<'_>,
    args: &[&str],
    failed: FailedStep,
) -> Result<Option<Materialized>, ExecError> {
    Ok(match git(ctx, None, args, false).await? {
        ProcessOutcome::Succeeded => None,
        ProcessOutcome::Cancelled => Some(Materialized::Ended(StepResult::Cancelled)),
        ProcessOutcome::Failed => Some(Materialized::CheckoutFailed(failed)),
    })
}

async fn stamp_config(
    ctx: &mut StepContext<'_>,
    dest_arg: &str,
) -> Result<Option<StepResult>, ExecError> {
    for (key, value) in SAFE_CONFIG {
        let args = ["-C", dest_arg, "config", "--local", key, value];
        if let Some(ended) = require(ctx, &args).await? {
            return Ok(Some(ended));
        }
    }
    Ok(None)
}

async fn apply_sparse(
    ctx: &mut StepContext<'_>,
    options: &Options,
    dest_arg: &str,
) -> Result<Option<Materialized>, ExecError> {
    if options.sparse.is_empty() {
        return Ok(None);
    }
    let mode = if options.cone { "--cone" } else { "--no-cone" };
    let mut owned: Vec<String> = vec![
        "-C".to_owned(),
        dest_arg.to_owned(),
        "sparse-checkout".to_owned(),
        "set".to_owned(),
        mode.to_owned(),
        "--".to_owned(),
    ];
    owned.extend(options.sparse.iter().cloned());
    let args: Vec<&str> = owned.iter().map(String::as_str).collect();
    step(ctx, &args, FailedStep::Other).await
}

pub(super) async fn probe(
    ctx: &mut StepContext<'_>,
    mirror: &Path,
    args: &[&str],
) -> Result<ProcessOutcome, ExecError> {
    git(ctx, Some(mirror), args, true).await
}

async fn attach_mirror(
    store: &StoreWriter,
    ctx: &mut StepContext<'_>,
    lease: &std::sync::Mutex<Option<Lease>>,
    mirror: &Path,
    facts: &TrustedFacts,
    dest_arg: &str,
) -> Result<Result<std::path::PathBuf, Materialized>, ExecError> {
    let mirror_abs = std::path::absolute(mirror)
        .with_context(|| format!("resolve {}", mirror.display()))
        .map_err(invalid)?;
    let objects = mirror_abs.join("objects");
    let leased = store.lease(&mirror_abs).await.map_err(invalid)?;
    let alternates = Path::new(dest_arg).join(".git/objects/info/alternates");
    tokio::fs::write(&alternates, format!("{}\n", objects.display()))
        .await
        .with_context(|| format!("write {}", alternates.display()))
        .map_err(invalid)?;
    hold(lease, leased);
    let clone_url = facts.clone_url();
    let remote = ["-C", dest_arg, "remote", "add", "origin", &clone_url];
    if let Some(ended) = require(ctx, &remote).await? {
        return Ok(Err(Materialized::Ended(ended)));
    }
    Ok(Ok(mirror_abs))
}

async fn fetch_depth(
    ctx: &mut StepContext<'_>,
    mirror_abs: &Path,
    dest_arg: &str,
    options: &Options,
    sha: &str,
) -> Result<Option<Materialized>, ExecError> {
    match options.depth {
        Depth::Full => {
            let check = [&["-C", dest_arg], TREE_PROBE.as_slice(), &[sha]].concat();
            if let Some(ended) = step(ctx, &check, FailedStep::Other).await? {
                return Ok(Some(ended));
            }
            let source = url::Url::from_file_path(mirror_abs)
                .map_err(|()| invalid("mirror path is not absolute"))?;
            let fetch = [
                "-C",
                dest_arg,
                "-c",
                "protocol.version=2",
                "-c",
                "core.alternateRefsCommand=true",
                "-c",
                "gc.auto=0",
                "fetch",
                "--no-auto-maintenance",
                "--quiet",
                "--no-tags",
                source.as_str(),
                "+refs/heads/*:refs/remotes/origin/*",
                "+refs/tags/*:refs/tags/*",
            ];
            if let Some(ended) = step(ctx, &fetch, FailedStep::Other).await? {
                return Ok(Some(ended));
            }
        }
        Depth::Last(1) => {
            let shallow = Path::new(dest_arg).join(".git/shallow");
            tokio::fs::write(&shallow, format!("{sha}\n"))
                .await
                .with_context(|| format!("write {}", shallow.display()))
                .map_err(invalid)?;
        }
        Depth::Last(count) => {
            let source = url::Url::from_file_path(mirror_abs)
                .map_err(|()| invalid("mirror path is not absolute"))?;
            let limit = format!("--depth={count}");
            let fetch = [
                "-C",
                dest_arg,
                "-c",
                "protocol.version=2",
                "-c",
                "core.alternateRefsCommand=true",
                "-c",
                "gc.auto=0",
                "fetch",
                "--no-auto-maintenance",
                "--quiet",
                "--no-tags",
                &limit,
                source.as_str(),
                sha,
            ];
            if let Some(ended) = step(ctx, &fetch, FailedStep::Other).await? {
                return Ok(Some(ended));
            }
        }
    }
    Ok(None)
}

async fn apply_tree(
    ctx: &mut StepContext<'_>,
    dest_arg: &str,
    sha: &str,
    options: &Options,
) -> Result<Option<Materialized>, ExecError> {
    let steps: [(FailedStep, &[&str]); 3] = [
        (FailedStep::ReadTree, &["-C", dest_arg, "read-tree", sha]),
        (
            FailedStep::CheckoutIndex,
            &["-C", dest_arg, "checkout-index", "-a", "-f", "-u"],
        ),
        (
            FailedStep::Other,
            &["-C", dest_arg, "update-ref", "--no-deref", "HEAD", sha],
        ),
    ];
    for (failed, args) in steps {
        if let Some(ended) = step(ctx, args, failed).await? {
            return Ok(Some(ended));
        }
    }
    apply_sparse(ctx, options, dest_arg).await
}

pub(super) async fn materialize(
    store: &StoreWriter,
    ctx: &mut StepContext<'_>,
    lease: &std::sync::Mutex<Option<Lease>>,
    mirror: &Path,
    facts: &TrustedFacts,
    options: &Options,
    sha: &str,
) -> Result<Materialized, ExecError> {
    let dest = ctx
        .workspace
        .to_str()
        .ok_or_else(|| invalid("workspace is not UTF-8"))?
        .to_owned();
    let dest_arg = dest.as_str();
    if let Some(ended) = require(ctx, &["init", "-q", dest_arg]).await? {
        return Ok(Materialized::Ended(ended));
    }
    if let Some(ended) = stamp_config(ctx, dest_arg).await? {
        return Ok(Materialized::Ended(ended));
    }
    let mirror_abs = match attach_mirror(store, ctx, lease, mirror, facts, dest_arg).await? {
        Ok(path) => path,
        Err(ended) => return Ok(ended),
    };
    if let Some(ended) = fetch_depth(ctx, &mirror_abs, dest_arg, options, sha).await? {
        return Ok(ended);
    }
    if let Some(ended) = apply_tree(ctx, dest_arg, sha, options).await? {
        return Ok(ended);
    }
    Ok(Materialized::Done)
}

pub(super) async fn empty_directory(
    path: &Path,
    cancel: Option<&JobCancel>,
) -> Result<Option<StepResult>> {
    let mut entries = tokio::fs::read_dir(path)
        .await
        .with_context(|| format!("read {}", path.display()))?;
    while let Some(entry) = entries.next_entry().await? {
        if cancel.is_some_and(JobCancel::is_cancelled) {
            return Ok(Some(StepResult::Cancelled));
        }
        let target = entry.path();
        if entry.file_type().await?.is_dir() {
            tokio::fs::remove_dir_all(&target).await
        } else {
            tokio::fs::remove_file(&target).await
        }
        .with_context(|| format!("remove {}", target.display()))?;
    }
    Ok(None)
}

pub(super) fn ensure_disjoint(workspace: &Path, guarded: &Path) -> Result<()> {
    let workspace = std::fs::canonicalize(workspace)
        .with_context(|| format!("resolve {}", workspace.display()))?;
    let guarded = match std::fs::canonicalize(guarded) {
        Ok(guarded) => guarded,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error).with_context(|| format!("resolve {}", guarded.display()));
        }
    };
    if workspace.starts_with(&guarded) || guarded.starts_with(&workspace) {
        bail!(
            "checkout: workspace {} and {} must not contain each other",
            workspace.display(),
            guarded.display()
        );
    }
    Ok(())
}
