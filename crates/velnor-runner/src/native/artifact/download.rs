// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::future::try_join_all;

use super::blob::Fetched;
use super::inputs::DownloadInputs;
use super::transfer::fetch_blob;
use super::twirp::{Client, Listed};
use super::zip::{MAX_DOWNLOAD_BYTES, TempZip, install};
use super::{Blocking, client, failed, search, validate_download_name, validate_name};
use crate::exec::{ExecError, StepContext, StepResult};
use crate::job_path::{JobRoots, clean_cur, lexical};

const PARALLEL_DOWNLOADS: usize = 5;

fn newest_per_name(listed: Vec<Listed>) -> Vec<Listed> {
    let mut newest: BTreeMap<String, Listed> = BTreeMap::new();
    for artifact in listed {
        match newest.get(&artifact.name) {
            Some(known) if known.id >= artifact.id => {}
            _ => {
                newest.insert(artifact.name.clone(), artifact);
            }
        }
    }
    let mut artifacts: Vec<Listed> = newest.into_values().collect();
    artifacts.sort_by_key(|artifact| std::cmp::Reverse(artifact.id));
    artifacts
}

async fn fetch(client: &Client, artifact: &Listed, temp: &TempZip) -> Result<Fetched, ExecError> {
    let url = client.signed_url(artifact).await.map_err(|e| failed(&e))?;
    let file = temp.file().map_err(|error| failed(&error))?;
    fetch_blob(&url, &file, MAX_DOWNLOAD_BYTES)
        .await
        .map_err(|error| failed(&error))
}

fn digest_matches(expected: Option<&str>, actual: &str) -> bool {
    expected.is_none_or(|expected| {
        expected
            .strip_prefix("sha256:")
            .is_some_and(|hex| hex.eq_ignore_ascii_case(actual))
    })
}

async fn place(
    blocking: &Blocking,
    roots: &Arc<JobRoots>,
    temp: &TempZip,
    target: PathBuf,
    raw_name: Option<String>,
) -> Result<(), ExecError> {
    let archive = temp.file().map_err(|error| failed(&error))?;
    let shown = temp.path().to_path_buf();
    let roots = Arc::clone(roots);
    blocking
        .run(move |stop| install(archive, &shown, &roots, &target, raw_name.as_deref(), stop))
        .await?
        .map_err(|error| failed(&error))
}

fn same_directory(handle: BorrowedFd<'_>, path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    let Ok(stat) = rustix::fs::fstat(handle) else {
        return false;
    };
    meta.is_dir()
        && i128::from(meta.dev()) == i128::from(stat.st_dev)
        && i128::from(meta.ino()) == i128::from(stat.st_ino)
}

#[cfg(target_os = "linux")]
fn fd_path(handle: BorrowedFd<'_>) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/self/fd/{}", handle.as_raw_fd())).ok()
}

#[cfg(target_vendor = "apple")]
fn fd_path(handle: BorrowedFd<'_>) -> Option<PathBuf> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    rustix::fs::getpath(handle)
        .ok()
        .map(|path| PathBuf::from(OsStr::from_bytes(path.as_bytes())))
}

#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn fd_path(_handle: BorrowedFd<'_>) -> Option<PathBuf> {
    None
}

fn reported_path(roots: &JobRoots, destination: &Path) -> Result<PathBuf, ExecError> {
    let lexical_path = lexical(destination);
    let Some((handle, resolved)) = roots
        .directory(destination, false)
        .map_err(|error| failed(&error))?
    else {
        return Ok(lexical_path);
    };
    let handle = handle.as_fd();
    if same_directory(handle, &lexical_path) {
        return Ok(lexical_path);
    }
    if same_directory(handle, &resolved) {
        return Ok(resolved);
    }
    if let Some(actual) = fd_path(handle)
        && same_directory(handle, &actual)
    {
        return Ok(actual);
    }
    Err(ExecError::Invalid(format!(
        "the downloaded directory {} has no usable path",
        destination.display()
    )))
}

async fn check_destination(
    blocking: &Blocking,
    roots: &Arc<JobRoots>,
    destination: &Path,
    declared: &str,
) -> Result<(), ExecError> {
    let roots = Arc::clone(roots);
    let destination = destination.to_path_buf();
    let checked = blocking
        .run(move |_| roots.directory(&destination, false).map(|_| ()))
        .await?;
    if let Err(error) = checked {
        return Err(ExecError::Invalid(format!(
            "the path input '{declared}' reaches {error}"
        )));
    }
    Ok(())
}

async fn reported_download_path(
    blocking: &Blocking,
    roots: &Arc<JobRoots>,
    destination: &Path,
) -> Result<PathBuf, ExecError> {
    let roots = Arc::clone(roots);
    let destination = destination.to_path_buf();
    blocking
        .run(move |_| reported_path(&roots, &destination))
        .await?
}

async fn download(
    ctx: &mut StepContext<'_>,
    inputs: &DownloadInputs,
    blocking: &Blocking,
) -> Result<StepResult, ExecError> {
    let home = ctx.env.get("HOME").map(PathBuf::from);
    let declared = inputs.path.as_deref().unwrap_or_default();
    let destination = clean_cur(&search::resolve(
        ctx.workspace,
        home.as_deref(),
        &search::with_home_prefix(home.as_deref(), declared),
    ));
    let roots = Arc::clone(&ctx.roots);
    check_destination(blocking, &roots, &destination, declared).await?;
    let client = client(ctx)?;
    let listed = client.list(None).await;
    client.drain_notes(ctx);
    let mut artifacts = newest_per_name(listed.map_err(|e| failed(&e))?);
    if let Some(pattern) = &inputs.pattern {
        artifacts.retain(|artifact| pattern.matches(&artifact.name));
    }
    let single = artifacts.len() == 1;
    for artifact in &artifacts {
        if single {
            validate_name(&artifact.name)?;
        } else {
            validate_download_name(&artifact.name)?;
        }
        ctx.log(&format!("- {} (ID: {})", artifact.name, artifact.id));
    }
    let mut mismatched = Vec::new();
    for batch in artifacts.chunks(PARALLEL_DOWNLOADS) {
        let temps: Vec<TempZip> = batch
            .iter()
            .map(|_| TempZip::new(&roots))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| failed(&error))?;
        let fetched = try_join_all(
            batch
                .iter()
                .zip(&temps)
                .map(|(artifact, temp)| fetch(&client, artifact, temp)),
        )
        .await;
        client.drain_notes(ctx);
        for ((artifact, temp), Fetched { sha256, raw_name }) in
            batch.iter().zip(&temps).zip(fetched?)
        {
            if !digest_matches(artifact.digest.as_deref(), &sha256) {
                mismatched.push(artifact.name.as_str());
                continue;
            }
            let target = if single {
                destination.clone()
            } else {
                destination.join(&artifact.name)
            };
            place(blocking, &roots, temp, target, raw_name).await?;
        }
    }
    if !mismatched.is_empty() {
        return Err(ExecError::Invalid(format!(
            "Digest validation failed for artifact(s): {}",
            mismatched.join(", ")
        )));
    }
    ctx.log(&format!(
        "Total of {} artifact(s) downloaded",
        artifacts.len()
    ));
    let reported = reported_download_path(blocking, &roots, &destination).await?;
    ctx.set_output("download-path", reported.to_string_lossy());
    Ok(StepResult::Succeeded)
}

pub(super) async fn run(
    ctx: &mut StepContext<'_>,
    blocking: &Blocking,
) -> Result<StepResult, ExecError> {
    let inputs = DownloadInputs::parse(&ctx.inputs)?;
    download(ctx, &inputs, blocking)
        .await
        .map_err(|error| ExecError::Invalid(format!("Unable to download artifact(s): {error}")))
}
