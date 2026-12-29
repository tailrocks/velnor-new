// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/mise.rs

use std::path::Path;

use super::cargo_shim;
use super::forward::{is_forwarded, is_later_step_mise};
use super::paths::require_confined;
use super::source::ToolsSource;
use super::{Mise, env_command};
use crate::exec::{ExecError, StepContext, append};
use crate::job_path::PinnedTemp;
use crate::native::mise_mbx::CargoRoute;

fn path_additions(computed: &str, current: &str, binary_dir: &str) -> Vec<String> {
    let entries = |path: &str| -> Vec<String> {
        path.split(':')
            .filter(|entry| !entry.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let computed = entries(computed);
    let current = entries(current);
    let prefix = (!current.is_empty())
        .then(|| {
            computed
                .windows(current.len())
                .position(|window| window == current)
        })
        .flatten();
    let additions: Vec<String> = match prefix {
        Some(index) => computed[..index].to_vec(),
        None => computed
            .into_iter()
            .filter(|entry| !current.contains(entry))
            .collect(),
    };
    additions
        .into_iter()
        .filter(|entry| entry != binary_dir)
        .collect()
}

async fn managed_paths(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
) -> Result<Option<Vec<String>>, ExecError> {
    match mise.capture(ctx, &["env", "--paths"]).await {
        Err(ExecError::Cancelled) => Err(ExecError::Cancelled),
        output => Ok(output.ok().map(|text| {
            text.lines()
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect()
        })),
    }
}

pub(super) async fn export(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
    source: &ToolsSource,
    route: CargoRoute,
    temp: &PinnedTemp,
) -> Result<(), ExecError> {
    let install = source.install();
    let redacted = mise.json(ctx, &["env", "--redacted", "--json"]).await?;
    for value in redacted.values() {
        ctx.add_mask(value);
    }
    let computed = mise.json(ctx, &["env", "--json"]).await?;
    let managed = managed_paths(ctx, mise).await?;
    let github_path = ctx.env.get("GITHUB_PATH").cloned().unwrap_or_default();
    let github_env = ctx.env.get("GITHUB_ENV").cloned().unwrap_or_default();
    let dir = install.store.bin.to_string_lossy().into_owned();
    let mut paths = vec![
        dir.clone(),
        install.store.shims.to_string_lossy().into_owned(),
    ];
    let mut variables = install
        .exports
        .iter()
        .filter(|(name, _)| is_later_step_mise(name))
        .map(|(name, value)| env_command(name, value))
        .collect::<Result<String, _>>()?;
    for (name, value) in &computed {
        if name == "PATH" {
            let mut added = managed
                .clone()
                .unwrap_or_else(|| path_additions(value, &mise.inherited_path, &dir));
            require_confined(&added, &install.store.directories()).await?;
            added.reverse();
            paths.extend(added);
        } else if is_forwarded(name, value, &install.store) {
            variables.push_str(&env_command(name, value)?);
        }
    }
    if route == CargoRoute::PinnedMbx {
        let shim = cargo_shim::write(ctx, mise, install, temp).await?;
        paths.push(shim.to_string_lossy().into_owned());
    }
    source.require_read_only(false).await?;
    append(
        Path::new(&github_path),
        (paths.join("\n") + "\n").as_bytes(),
    )
    .await?;
    append(Path::new(&github_env), variables.as_bytes()).await
}
