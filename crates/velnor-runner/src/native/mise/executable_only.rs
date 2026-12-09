// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use super::Install;
use super::env_command;
use super::forward::is_later_step_mise;
use crate::exec::{ExecError, StepContext, StepResult, append};

pub(super) fn require_runner_temp(directory: &str, ctx: &StepContext<'_>) -> Result<(), ExecError> {
    if Path::new(directory) == ctx.temp {
        return Ok(());
    }
    Err(ExecError::Unsupported(
        "jdx/mise-action input 'working_directory' must be the runner temp directory in velnor-runner"
            .to_owned(),
    ))
}

pub(super) async fn binary_only(
    ctx: &mut StepContext<'_>,
    install: &Install,
) -> Result<StepResult, ExecError> {
    let github_path = ctx.env.get("GITHUB_PATH").cloned().unwrap_or_default();
    let github_env = ctx.env.get("GITHUB_ENV").cloned().unwrap_or_default();
    let line = format!("{}\n", install.store.bin.to_string_lossy());
    let variables = install
        .exports
        .iter()
        .filter(|(name, _)| is_later_step_mise(name))
        .map(|(name, value)| env_command(name, value))
        .collect::<Result<String, _>>()?;
    append(Path::new(&github_path), line.as_bytes()).await?;
    append(Path::new(&github_env), variables.as_bytes()).await?;
    Ok(StepResult::Succeeded)
}
