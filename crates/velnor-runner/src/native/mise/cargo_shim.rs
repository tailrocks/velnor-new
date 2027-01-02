// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use velnor_model::{MBX_SHIM_MODE, MBX_TOOL};

use super::Install;
use super::child::Mise;
use crate::exec::{ExecError, StepContext};
use crate::job_path::PinnedTemp;

mod locate;
mod publish;

use locate::locate_pinned;
use publish::publish;

const COMMAND: &str = "mbx";
const SHIM_PATH: &str = "MBX_CARGO_SHIM_PATH";
const ACTIVE_WRAPPERS: &str = "__MISE_ACTIVE_WRAPPERS";

fn io(action: &str, path: &Path) -> impl FnOnce(std::io::Error) -> ExecError {
    let context = format!("{action} {}", path.display());
    move |source| ExecError::io(context, source)
}

fn shell_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

async fn captured(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
    args: &[&str],
) -> Result<String, ExecError> {
    Ok(mise.attempt(ctx, args).await?.unwrap_or_default())
}

async fn pinned_mbx(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
    install: &Install,
) -> Result<PathBuf, ExecError> {
    let root = captured(ctx, mise, &["where", MBX_TOOL]).await?;
    let listed = captured(ctx, mise, &["which", COMMAND]).await?;
    let store: Vec<PathBuf> = install
        .store
        .directories()
        .into_iter()
        .map(|(_, directory)| directory.to_path_buf())
        .collect();
    let real = tokio::task::spawn_blocking(move || {
        let store: Vec<&Path> = store.iter().map(PathBuf::as_path).collect();
        locate_pinned(&root, &listed, &store, |path: &Path| {
            std::fs::canonicalize(path)
        })
    })
    .await
    .map_err(|error| {
        ExecError::Invalid(format!("mise policy: resolving {COMMAND} failed: {error}"))
    })??;
    let meta = tokio::fs::metadata(&real)
        .await
        .map_err(io("stat", &real))?;
    if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
        return Err(ExecError::Invalid(format!(
            "mise policy: {COMMAND} {} is not an executable file",
            real.display()
        )));
    }
    Ok(real)
}

pub(super) async fn write_target(temp: &PinnedTemp, mbx: &Path) -> Result<PathBuf, ExecError> {
    let directory = temp.control_shown().join("command-wrappers/bin");
    let shim = directory.join("cargo");
    let script = format!(
        "#!/bin/sh\n{MBX_SHIM_MODE}=1 {SHIM_PATH}={} {ACTIVE_WRAPPERS}='[\"cargo\"]' exec {} \"$@\"\n",
        shell_quoted(&shim.to_string_lossy()),
        shell_quoted(&mbx.to_string_lossy()),
    );
    publish(temp, &directory, script).await?;
    Ok(directory)
}

pub(super) async fn write(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
    install: &Install,
    temp: &PinnedTemp,
) -> Result<(PathBuf, PathBuf), ExecError> {
    let mbx = pinned_mbx(ctx, mise, install).await?;
    let shim = write_target(temp, &mbx).await?;
    Ok((shim, mbx))
}
