// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use super::inputs::MiseInputs;
use super::tools::resolve;
use super::{Install, env_command, locate_binary};
use crate::exec::{ExecError, StepContext, StepResult, append};
use crate::store::store_root;

const EXECUTABLE_ONLY_EXPORTS: [&str; 5] = [
    "MISE_DATA_DIR",
    "MISE_SHIMS_DIR",
    "MISE_AUTO_INSTALL",
    "MISE_CARGO_HOME",
    "MISE_RUSTUP_HOME",
];

pub(super) async fn binary_only(
    inputs: &MiseInputs,
    directory: &str,
    ctx: &mut StepContext<'_>,
) -> Result<StepResult, ExecError> {
    if Path::new(directory) != ctx.temp {
        return Err(ExecError::Unsupported(
            "jdx/mise-action input 'working_directory' must be the runner temp directory in velnor-runner"
                .to_owned(),
        ));
    }
    let tools = resolve(&store_root().join("tools"));
    let binary = locate_binary(inputs, &tools).await?;
    let install = Install::new(ctx, &tools, "", binary);
    let github_path = ctx.env.get("GITHUB_PATH").cloned().unwrap_or_default();
    let github_env = ctx.env.get("GITHUB_ENV").cloned().unwrap_or_default();
    let line = format!("{}\n", install.store.bin.to_string_lossy());
    let variables = install
        .exports
        .iter()
        .filter(|(name, _)| EXECUTABLE_ONLY_EXPORTS.contains(&name.as_str()))
        .map(|(name, value)| env_command(name, value))
        .collect::<String>();
    append(Path::new(&github_path), line.as_bytes()).await?;
    append(Path::new(&github_env), variables.as_bytes()).await?;
    Ok(StepResult::Succeeded)
}
