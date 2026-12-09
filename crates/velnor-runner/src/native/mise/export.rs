// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/mise.rs

use std::path::Path;

use super::isolation::Isolation;
use super::paths::require_confined;
use super::{Install, Mise, env_command};
use crate::exec::{ExecError, StepContext, append};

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
    isolation: &Isolation,
) -> Result<Option<Vec<String>>, ExecError> {
    match mise.capture(ctx, &["env", "--paths"]).await {
        Err(ExecError::Cancelled) => Err(ExecError::Cancelled),
        output => Ok(output.ok().map(|text| {
            text.lines()
                .filter(|line| !line.is_empty())
                .map(|line| isolation.to_workspace(line))
                .collect()
        })),
    }
}

pub(super) async fn export(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
    isolation: &Isolation,
    install: &Install,
    shim: Option<&Path>,
) -> Result<(), ExecError> {
    let redacted = mise
        .json(ctx, isolation, &["env", "--redacted", "--json"])
        .await?;
    for value in redacted.values() {
        ctx.add_mask(value);
    }
    let computed = mise.json(ctx, isolation, &["env", "--json"]).await?;
    let managed = managed_paths(ctx, mise, isolation).await?;
    let github_path = ctx.env.get("GITHUB_PATH").cloned().unwrap_or_default();
    let github_env = ctx.env.get("GITHUB_ENV").cloned().unwrap_or_default();
    let dir = install.store.bin.to_string_lossy().into_owned();
    let mut paths = vec![
        dir.clone(),
        install.store.shims.to_string_lossy().into_owned(),
    ];
    let mut variables: String = install
        .exports
        .iter()
        .map(|(name, value)| env_command(name, value))
        .collect();
    for (name, value) in &computed {
        if name.eq_ignore_ascii_case("PATH") {
            let mut added = managed
                .clone()
                .unwrap_or_else(|| path_additions(value, &mise.inherited_path, &dir));
            require_confined(&added, &install.store.directories()).await?;
            added.reverse();
            paths.extend(added);
        } else if name != "CARGO_HOME" || Path::new(value) != install.store.cargo_home {
            variables.push_str(&env_command(name, value));
        }
    }
    paths.extend(shim.map(|directory| directory.to_string_lossy().into_owned()));
    install.require_read_only(false).await?;
    append(
        Path::new(&github_path),
        (paths.join("\n") + "\n").as_bytes(),
    )
    .await?;
    append(Path::new(&github_env), variables.as_bytes()).await
}
