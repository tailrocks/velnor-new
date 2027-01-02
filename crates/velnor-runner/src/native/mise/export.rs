// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/mise.rs

use std::collections::BTreeMap;
use std::path::Path;

use super::cargo_shim;
use super::child::Mise;
use super::env_command;
use super::forward::{is_forwarded, is_later_step_mise};
use super::inputs::MiseInputs;
use super::paths::require_confined;
use super::source::ToolsSource;
use super::{HIGH_DECISION_ENV, tool_variable};
use crate::exec::{ExecError, StepContext, append};
use crate::job_path::PinnedTemp;
use crate::native::mise_mbx::CargoRoute;

pub(super) struct ActivationData {
    pub(super) bin_dirs: Vec<String>,
    pub(super) env_exports: Vec<(String, String)>,
    pub(super) tool_versions: Vec<(String, String)>,
    pub(super) mbx_cargo_shim_target: Option<String>,
}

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
    Ok(mise.attempt(ctx, &["env", "--paths"]).await?.map(|text| {
        text.lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()
    }))
}

fn version_of(value: &serde_json::Value) -> Option<&str> {
    match value {
        serde_json::Value::Array(entries) => entries.iter().find_map(|entry| {
            let object = entry.as_object()?;
            object
                .get("version")
                .or_else(|| object.get("requested_version"))
                .and_then(serde_json::Value::as_str)
        }),
        serde_json::Value::Object(entry) => entry
            .get("version")
            .or_else(|| entry.get("requested_version"))
            .and_then(serde_json::Value::as_str),
        _ => None,
    }
}

async fn tool_versions(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
) -> Result<Vec<(String, String)>, ExecError> {
    let Some(text) = mise.attempt(ctx, &["ls", "--json"]).await? else {
        return Ok(Vec::new());
    };
    let Ok(serde_json::Value::Object(tools)) = serde_json::from_str::<serde_json::Value>(&text)
    else {
        return Ok(Vec::new());
    };
    let mut versions = BTreeMap::new();
    for (name, value) in tools {
        if let Some(version) = version_of(&value) {
            versions.insert(name, version.to_owned());
        }
    }
    Ok(versions.into_iter().collect())
}

fn forwarded_exports(
    computed: &BTreeMap<String, String>,
    source: &ToolsSource,
) -> Vec<(String, String)> {
    let store = &source.install().store;
    computed
        .iter()
        .filter(|(name, value)| name.as_str() != "PATH" && is_forwarded(name, value, store))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

async fn add_paths(
    paths: &mut Vec<String>,
    computed: &BTreeMap<String, String>,
    managed: Option<&Vec<String>>,
    mise: &Mise,
    source: &ToolsSource,
    binary_dir: &str,
) -> Result<Vec<String>, ExecError> {
    let Some(value) = computed.get("PATH") else {
        return Ok(Vec::new());
    };
    let mut added = managed
        .cloned()
        .unwrap_or_else(|| path_additions(value, mise.inherited_path(), binary_dir));
    require_confined(&added, &source.install().store.directories()).await?;
    let recorded = added.clone();
    added.reverse();
    paths.extend(added);
    Ok(recorded)
}

pub(super) async fn export(
    ctx: &mut StepContext<'_>,
    mise: &Mise,
    source: &ToolsSource,
    route: CargoRoute,
    temp: &PinnedTemp,
    inputs: &MiseInputs,
) -> Result<Option<ActivationData>, ExecError> {
    let install = source.install();
    let mut computed = BTreeMap::new();
    let mut managed = None;
    if inputs.paths.env {
        let redacted = mise.json(ctx, &["env", "--redacted", "--json"]).await?;
        for value in redacted.values() {
            ctx.add_mask(value);
        }
        computed = mise.json(ctx, &["env", "--json"]).await?;
        managed = managed_paths(ctx, mise).await?;
    }
    let github_path = ctx.env.get("GITHUB_PATH").cloned().unwrap_or_default();
    let github_env = ctx.env.get("GITHUB_ENV").cloned().unwrap_or_default();
    let dir = install.store.bin.to_string_lossy().into_owned();
    let mut paths = Vec::new();
    if inputs.paths.export_path {
        paths.push(dir.clone());
        if inputs.paths.add_shims_to_path {
            paths.push(install.store.shims.to_string_lossy().into_owned());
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
    let mut activation = None;
    if inputs.paths.env {
        let versions = tool_versions(ctx, mise).await?;
        for (name, value) in &versions {
            variables.push_str(&env_command(&tool_variable(name), value)?);
        }
        let exports = forwarded_exports(&computed, source);
        for (name, value) in &exports {
            variables.push_str(&env_command(name, value)?);
        }
        if inputs.paths.export_path {
            let bin_dirs =
                add_paths(&mut paths, &computed, managed.as_ref(), mise, source, &dir).await?;
            activation = Some(ActivationData {
                bin_dirs,
                env_exports: exports,
                tool_versions: versions,
                mbx_cargo_shim_target: None,
            });
        }
    }
    if route == CargoRoute::PinnedMbx && inputs.paths.export_path {
        let (shim, mbx) = cargo_shim::write(ctx, mise, install, temp).await?;
        paths.push(shim.to_string_lossy().into_owned());
        if let Some(data) = activation.as_mut() {
            data.mbx_cargo_shim_target = Some(mbx.to_string_lossy().into_owned());
        }
    }
    source.require_read_only(false).await?;
    mise.guard(ctx.cancel.as_ref()).await?;
    mise.verify_binary().await?;
    if inputs.paths.export_path {
        append(
            Path::new(&github_path),
            (paths.join("\n") + "\n").as_bytes(),
        )
        .await?;
    }
    append(Path::new(&github_env), variables.as_bytes()).await?;
    Ok(activation)
}
