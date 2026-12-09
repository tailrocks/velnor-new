// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use velnor_model::{MBX_SHIM_MODE, MBX_TOOL};

use super::paths::require_confined;
use super::{Install, Mise};
use crate::exec::{ExecError, StepContext};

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

fn not_installed(detail: &str) -> ExecError {
    ExecError::Invalid(format!(
        "mise policy: tool '{MBX_TOOL}' is not installed in the tools store{detail}"
    ))
}

async fn captured(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
    args: &[&str],
) -> Result<Option<String>, ExecError> {
    match mise.capture(ctx, args).await {
        Err(ExecError::Cancelled) => Err(ExecError::Cancelled),
        Err(_) => Ok(None),
        Ok(text) => Ok(Some(text.trim().to_owned())),
    }
}

async fn pinned_mbx(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
    install: &Install,
) -> Result<PathBuf, ExecError> {
    let Some(root) = captured(ctx, mise, &["where", MBX_TOOL]).await? else {
        return Err(not_installed(""));
    };
    let Some(listed) = captured(ctx, mise, &["which", COMMAND]).await? else {
        return Err(not_installed(&format!(" (mise cannot resolve {COMMAND})")));
    };
    let directories = install.store.directories();
    let root_path = PathBuf::from(&root);
    if !root_path.is_absolute() || tokio::fs::symlink_metadata(&root_path).await.is_err() {
        return Err(not_installed(&format!(" ({root})")));
    }
    require_confined(std::slice::from_ref(&root), &directories).await?;
    require_confined(std::slice::from_ref(&listed), &directories).await?;
    let real_root = tokio::fs::canonicalize(&root_path)
        .await
        .map_err(io("resolve", &root_path))?;
    let located = Path::new(&listed);
    let real = tokio::fs::canonicalize(located)
        .await
        .map_err(io("resolve", located))?;
    if !real.starts_with(&real_root) {
        return Err(ExecError::Invalid(format!(
            "mise policy: {COMMAND} {listed} is not provided by tool '{MBX_TOOL}' under {root}"
        )));
    }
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

pub(super) async fn write(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
    install: &Install,
) -> Result<PathBuf, ExecError> {
    let mbx = pinned_mbx(ctx, mise, install).await?;
    let directory = ctx.temp.join("command-wrappers/bin");
    let shim = directory.join("cargo");
    let script = format!(
        "#!/bin/sh\n{MBX_SHIM_MODE}=1 {SHIM_PATH}={} {ACTIVE_WRAPPERS}='[\"cargo\"]' exec {} \"$@\"\n",
        shell_quoted(&shim.to_string_lossy()),
        shell_quoted(&mbx.to_string_lossy()),
    );
    tokio::fs::create_dir_all(&directory)
        .await
        .map_err(io("create", &directory))?;
    let staged = directory.join("cargo.staged");
    tokio::fs::write(&staged, script)
        .await
        .map_err(io("write", &staged))?;
    tokio::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))
        .await
        .map_err(io("chmod", &staged))?;
    tokio::fs::rename(&staged, &shim)
        .await
        .map_err(io("rename", &staged))?;
    Ok(directory)
}
