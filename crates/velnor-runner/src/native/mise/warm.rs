// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::cargo_shim;
use super::env_command;
use super::forward::{is_forwarded, is_later_step_mise};
use super::index::Index;
use super::inputs::MiseInputs;
use super::paths::require_confined;
use super::readonly::require_read_only_store;
use super::source::{Install, ToolsSource};
use super::{HIGH_DECISION_ENV, tool_variable};
use crate::exec::{ExecError, StepContext, append};
use crate::job_path::PinnedTemp;
use crate::native::mise_mbx::CargoRoute;

fn executable_confined(path: &Path, directories: &[(&str, &Path)]) -> bool {
    if !std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    {
        return false;
    }
    directories
        .iter()
        .any(|(_, directory)| path.starts_with(directory))
}

pub(super) async fn verify_read_only(
    source: &ToolsSource,
    tools_root: &Path,
    owner_hash: &str,
    tools_key: &str,
) -> Result<(), ExecError> {
    let install = source.install();
    let index_dir = tools_root.join(crate::broker::tools_index::index_relative(
        owner_hash, tools_key,
    ));
    let mut directories: Vec<(&str, &Path)> = install.store.directories().to_vec();
    directories.push(("the tools index directory", index_dir.as_path()));
    require_read_only_store(&install.tools, &directories, true).await
}

pub(super) async fn export_index(
    ctx: &mut StepContext<'_>,
    source: &ToolsSource,
    index: &Index,
    inputs: &MiseInputs,
    route: CargoRoute,
    temp: &PinnedTemp,
) -> Result<(), ExecError> {
    let install: &Install = source.install();
    let store_dirs = install.store.directories();
    let github_path = ctx.env.get("GITHUB_PATH").cloned().unwrap_or_default();
    let github_env = ctx.env.get("GITHUB_ENV").cloned().unwrap_or_default();
    let directories: Vec<(&str, &Path)> = store_dirs
        .iter()
        .map(|(role, path)| (*role, *path))
        .collect();
    let mut paths = Vec::new();
    if inputs.paths.export_path {
        paths.push(install.store.bin.to_string_lossy().into_owned());
        if inputs.paths.add_shims_to_path {
            paths.push(install.store.shims.to_string_lossy().into_owned());
        }
        if inputs.paths.env && !index.bin_dirs.is_empty() {
            require_confined(&index.bin_dirs, &directories).await?;
            paths.extend(index.bin_dirs.iter().rev().cloned());
        }
        if route == CargoRoute::PinnedMbx {
            let target = index.mbx_cargo_shim_target.as_deref().ok_or_else(|| {
                ExecError::Invalid(
                    "mise policy: the tools index has no mbx cargo shim target".to_owned(),
                )
            })?;
            let target_path = Path::new(target);
            require_confined(&[target.to_owned()], &directories).await?;
            if !executable_confined(target_path, &directories) {
                return Err(ExecError::Invalid(format!(
                    "mise policy: mbx cargo shim target {target} is not an executable file in the read-only tools store"
                )));
            }
            let shim = cargo_shim::write_target(temp, target_path).await?;
            paths.push(shim.to_string_lossy().into_owned());
        }
    }
    let mut variables = install
        .exports
        .iter()
        .filter(|(name, _)| is_later_step_mise(name))
        .map(|(name, value)| env_command(name, value))
        .collect::<Result<String, _>>()?;
    for (name, value) in HIGH_DECISION_ENV {
        variables.push_str(&env_command(name, value)?);
    }
    if inputs.paths.env {
        for (name, value) in &index.env_exports {
            if name != "PATH" && is_forwarded(name, value, &install.store) {
                variables.push_str(&env_command(name, value)?);
            }
        }
        for (name, value) in &index.tool_versions {
            variables.push_str(&env_command(&tool_variable(name), value)?);
        }
    }
    if inputs.paths.export_path {
        append(
            Path::new(&github_path),
            (paths.join("\n") + "\n").as_bytes(),
        )
        .await?;
    }
    append(Path::new(&github_env), variables.as_bytes()).await
}
