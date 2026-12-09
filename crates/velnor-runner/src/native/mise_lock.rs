// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/mise.rs

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::git;
use super::mise_policy::require_supported_values;
use crate::broker::{TrustedFacts, mirror_path};
use crate::exec::{ExecError, StepContext};
use crate::store::store_root;

const CONFIG: &str = "mise.toml";
const LOCK: &str = "mise.lock";
const RUST_TOOLCHAIN: &str = "rust-toolchain.toml";
const TOP_LEVEL_KEYS: [&str; 6] = ["env", "min_version", "settings", "tasks", "tools", "vars"];
const SETTINGS: [&str; 8] = [
    "cargo.binstall",
    "http_retries",
    "http_timeout",
    "idiomatic_version_file",
    "idiomatic_version_file_enable_tools",
    "jobs",
    "locked",
    "lockfile",
];

fn invalid(message: impl Into<String>) -> ExecError {
    ExecError::Invalid(message.into())
}

pub(super) fn is_valid_mise_version(value: &str) -> bool {
    let bounds = [(4, 2000, 9999), (2, 1, 12), (2, 1, 31)];
    let parts: Vec<&str> = value.split('.').collect();
    parts.len() == bounds.len()
        && parts.iter().zip(bounds).all(|(part, (width, low, high))| {
            part.len() <= width
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && part
                    .parse::<u32>()
                    .is_ok_and(|number| (low..=high).contains(&number))
        })
}

pub(super) fn lock_tool_keys(lock_toml: &str) -> Result<BTreeSet<String>, ExecError> {
    let table: toml::Table = lock_toml
        .parse()
        .map_err(|error| invalid(format!("mise.lock is not valid TOML: {error}")))?;
    Ok(table
        .get("tools")
        .and_then(toml::Value::as_table)
        .map_or_default(|tools| tools.keys().cloned().collect()))
}

fn is_tool_key(token: &str) -> bool {
    token.len() <= 200
        && token.bytes().any(|byte| byte.is_ascii_alphanumeric())
        && token.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':' | b'/' | b'+')
        })
        && !token.starts_with(['.', ':', '/', '-'])
        && !token.contains("..")
}

fn validate_install_args(install_args: &str, lock_toml: &str) -> Result<(), ExecError> {
    let committed = lock_tool_keys(lock_toml)?;
    for token in install_args.split_whitespace() {
        if !is_tool_key(token) {
            return Err(invalid(format!(
                "mise install_args token '{token}' is not a bare tool key"
            )));
        }
        if !committed.contains(token) {
            return Err(invalid(format!(
                "mise install_args token '{token}' is not in the committed mise.lock"
            )));
        }
    }
    Ok(())
}

pub(super) struct AcceptedConfig {
    pub(super) config: String,
    pub(super) lock: String,
    pub(super) rust_toolchain: Option<String>,
}

pub(super) struct KeyFiles {
    pub(super) lock: Option<String>,
    pub(super) rust_toolchain: Option<String>,
}

impl From<&AcceptedConfig> for KeyFiles {
    fn from(accepted: &AcceptedConfig) -> Self {
        Self {
            lock: Some(accepted.lock.clone()),
            rust_toolchain: accepted.rust_toolchain.clone(),
        }
    }
}

#[derive(Deserialize)]
struct LoadedConfig {
    path: PathBuf,
}

pub(super) fn require_sole_config(expected: &Path, config_listing: &str) -> Result<(), ExecError> {
    let loaded: Vec<LoadedConfig> = serde_json::from_str(config_listing)
        .map_err(|error| invalid(format!("mise config ls --json output: {error}")))?;
    if loaded.len() == 1 && loaded[0].path == expected {
        return Ok(());
    }
    let listed: Vec<String> = loaded
        .iter()
        .map(|config| config.path.display().to_string())
        .collect();
    Err(ExecError::Unsupported(format!(
        "mise policy: mise loads [{}] but only {} is supported by velnor-runner",
        listed.join(", "),
        expected.display()
    )))
}

fn require_regular_file(listing: &str, name: &str) -> Result<(), ExecError> {
    let regular = listing.lines().any(|line| {
        line.split_once('\t').is_some_and(|(meta, path)| {
            let fields: Vec<&str> = meta.split_whitespace().collect();
            path == name && matches!(fields.as_slice(), ["100644" | "100755", "blob", _])
        })
    });
    if regular {
        return Ok(());
    }
    Err(invalid(format!(
        "mise policy: {name} is missing from the trusted commit or is not a regular file"
    )))
}

fn is_listed(listing: &str, name: &str) -> bool {
    listing
        .lines()
        .any(|line| line.split_once('\t').is_some_and(|(_, path)| path == name))
}

async fn read_optional(
    ctx: &mut StepContext<'_>,
    mirror: &Path,
    sha: &str,
    listing: &str,
    name: &str,
) -> Result<Option<String>, ExecError> {
    if !is_listed(listing, name) {
        return Ok(None);
    }
    require_regular_file(listing, name)?;
    Ok(Some(git::read_blob(ctx, mirror, sha, name).await?))
}

async fn list_committed(
    ctx: &mut StepContext<'_>,
    facts: &TrustedFacts,
) -> Result<(PathBuf, String), ExecError> {
    let mirror =
        mirror_path(&store_root(), facts).map_err(|error| invalid(format!("{error:#}")))?;
    let args = [
        "ls-tree",
        facts.sha.as_str(),
        "--",
        CONFIG,
        LOCK,
        RUST_TOOLCHAIN,
    ];
    let listing = git::capture(ctx, Some(&mirror), &args).await?;
    Ok((mirror, listing))
}

pub(super) async fn read_key_files(
    ctx: &mut StepContext<'_>,
    facts: &TrustedFacts,
) -> Result<KeyFiles, ExecError> {
    let (mirror, listing) = list_committed(ctx, facts).await?;
    let sha = facts.sha.as_str();
    Ok(KeyFiles {
        lock: read_optional(ctx, &mirror, sha, &listing, LOCK).await?,
        rust_toolchain: read_optional(ctx, &mirror, sha, &listing, RUST_TOOLCHAIN).await?,
    })
}

pub(super) async fn read_committed(
    ctx: &mut StepContext<'_>,
    facts: &TrustedFacts,
) -> Result<AcceptedConfig, ExecError> {
    let (mirror, listing) = list_committed(ctx, facts).await?;
    let sha = facts.sha.as_str();
    require_regular_file(&listing, CONFIG)?;
    require_regular_file(&listing, LOCK)?;
    let rust_toolchain = read_optional(ctx, &mirror, sha, &listing, RUST_TOOLCHAIN).await?;
    Ok(AcceptedConfig {
        config: git::read_blob(ctx, &mirror, sha, CONFIG).await?,
        lock: git::read_blob(ctx, &mirror, sha, LOCK).await?,
        rust_toolchain,
    })
}

pub(super) fn refuse(what: &str) -> ExecError {
    ExecError::Unsupported(format!(
        "mise policy: {what} is not supported by velnor-runner"
    ))
}

fn setting_names(prefix: &str, settings: &toml::Table, names: &mut Vec<String>) {
    for (key, value) in settings {
        let name = format!("{prefix}{key}");
        match value {
            toml::Value::Table(inner) => setting_names(&format!("{name}."), inner, names),
            _ => names.push(name),
        }
    }
}

fn require_supported_keys(config: &toml::Table) -> Result<(), ExecError> {
    if let Some(key) = config
        .keys()
        .find(|key| !TOP_LEVEL_KEYS.contains(&key.as_str()))
    {
        return Err(refuse(&format!("{CONFIG} key '{key}'")));
    }
    let mut names = Vec::new();
    if let Some(settings) = config.get("settings").and_then(toml::Value::as_table) {
        setting_names("", settings, &mut names);
    }
    match names.iter().find(|name| !SETTINGS.contains(&name.as_str())) {
        Some(name) => Err(refuse(&format!("[settings] key '{name}'"))),
        None => Ok(()),
    }
}

fn require_supported_directives(config: &toml::Table) -> Result<(), ExecError> {
    for section in ["env", "vars"] {
        let tables: Vec<&toml::Table> = match config.get(section) {
            Some(toml::Value::Table(table)) => vec![table],
            Some(toml::Value::Array(entries)) => {
                entries.iter().filter_map(toml::Value::as_table).collect()
            }
            _ => Vec::new(),
        };
        for table in tables {
            let unsupported = match table.get("_") {
                None => None,
                Some(toml::Value::Table(directives)) => {
                    directives.keys().next().map(|name| format!("_.{name}"))
                }
                Some(_) => Some("_".to_owned()),
            };
            if let Some(name) = unsupported {
                return Err(refuse(&format!("[{section}] {name}")));
            }
        }
    }
    Ok(())
}

fn is_toml(name: &str) -> bool {
    Path::new(name).extension().is_some_and(|ext| ext == "toml")
}

fn is_toml_named(name: &str, stem: &str) -> bool {
    name.starts_with(stem) && is_toml(name)
}

fn is_other_mise_config(relative: &str) -> bool {
    if relative == CONFIG {
        return false;
    }
    let lower = relative.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('/').collect();
    match parts.as_slice() {
        [name] => {
            matches!(
                *name,
                ".tool-versions" | ".miserc.toml" | ".miserc.local.toml" | "miserc.toml"
            ) || is_toml_named(name, "mise.")
                || is_toml_named(name, ".mise.")
        }
        [".config", name] => is_toml_named(name, "mise."),
        [".config", "mise", name] => is_toml_named(name, "config.") || is_toml_named(name, "mise."),
        ["mise" | ".mise", name] => is_toml_named(name, "config."),
        ["mise" | ".mise", "conf.d", name] | [".config", "mise", "conf.d", name] => is_toml(name),
        ["mise" | ".mise", "conf.d", _, name] | [".config", "mise", "conf.d", _, name] => {
            is_toml_named(name, "mise.")
        }
        _ => false,
    }
}

fn is_config_directory(relative: &str) -> bool {
    let lower = relative.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('/').collect();
    matches!(
        parts.as_slice(),
        [".mise" | "mise" | ".config"]
            | [".config", "mise"]
            | ["mise" | ".mise", "conf.d"]
            | [".config", "mise", "conf.d"]
            | ["mise" | ".mise", "conf.d", _]
            | [".config", "mise", "conf.d", _]
    )
}

async fn committed_other_configs(
    ctx: &mut StepContext<'_>,
    mirror: &Path,
    sha: &str,
    found: &mut BTreeSet<String>,
) -> Result<(), ExecError> {
    let root = git::capture(ctx, Some(mirror), &["ls-tree", "-z", sha]).await?;
    let below = git::capture(
        ctx,
        Some(mirror),
        &["ls-tree", "-r", "-z", sha, "--", ".mise", "mise", ".config"],
    )
    .await?;
    for record in root.split('\0').chain(below.split('\0')) {
        if let Some((meta, path)) = record.split_once('\t') {
            let symlink = meta.starts_with("120000");
            if is_other_mise_config(path) || (symlink && is_config_directory(path)) {
                found.insert(path.to_owned());
            }
        }
    }
    Ok(())
}

async fn work_tree_other_configs(
    workspace: &Path,
    found: &mut BTreeSet<String>,
) -> Result<(), ExecError> {
    let mut pending = vec![String::new()];
    while let Some(relative) = pending.pop() {
        let directory = workspace.join(&relative);
        let mut entries = match tokio::fs::read_dir(&directory).await {
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => continue,
            listed => listed
                .map_err(|source| ExecError::io(format!("read {}", directory.display()), source))?,
        };
        while let Some(entry) = entries
            .next_entry()
            .await
            .map_err(|source| ExecError::io(format!("read {}", directory.display()), source))?
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = if relative.is_empty() {
                name
            } else {
                format!("{relative}/{name}")
            };
            let kind = tokio::fs::symlink_metadata(entry.path())
                .await
                .map_err(|source| {
                    ExecError::io(format!("stat {}", entry.path().display()), source)
                })?
                .file_type();
            if is_other_mise_config(&path) || (is_config_directory(&path) && kind.is_symlink()) {
                found.insert(path);
            } else if is_config_directory(&path) && kind.is_dir() {
                pending.push(path);
            }
        }
    }
    Ok(())
}

async fn require_no_other_config(
    ctx: &mut StepContext<'_>,
    facts: &TrustedFacts,
) -> Result<(), ExecError> {
    let mirror =
        mirror_path(&store_root(), facts).map_err(|error| invalid(format!("{error:#}")))?;
    let mut found = BTreeSet::new();
    committed_other_configs(ctx, &mirror, facts.sha.as_str(), &mut found).await?;
    work_tree_other_configs(ctx.workspace, &mut found).await?;
    match found.first() {
        Some(name) => Err(refuse(&format!("workspace config file '{name}'"))),
        None => Ok(()),
    }
}

async fn resolve_locked_mise_config(
    ctx: &mut StepContext<'_>,
    facts: &TrustedFacts,
) -> Result<AcceptedConfig, ExecError> {
    let accepted = read_committed(ctx, facts).await?;
    let config: toml::Table = accepted
        .config
        .parse()
        .map_err(|error| invalid(format!("{CONFIG} is not valid TOML: {error}")))?;
    let locked = config
        .get("settings")
        .and_then(toml::Value::as_table)
        .and_then(|settings| settings.get("lockfile"))
        .and_then(toml::Value::as_bool)
        == Some(true);
    if !locked {
        return Err(invalid(format!(
            "mise policy: {CONFIG} does not set [settings] lockfile = true"
        )));
    }
    require_supported_keys(&config)?;
    require_supported_directives(&config)?;
    let lock: toml::Table = accepted
        .lock
        .parse()
        .map_err(|error| invalid(format!("mise.lock is not valid TOML: {error}")))?;
    require_supported_values(&config, &lock)?;
    require_no_other_config(ctx, facts).await?;
    Ok(accepted)
}

pub(super) async fn enforce_locked_mise_policy(
    ctx: &mut StepContext<'_>,
    facts: &TrustedFacts,
    install_args: &str,
) -> Result<AcceptedConfig, ExecError> {
    let accepted = resolve_locked_mise_config(ctx, facts).await?;
    validate_install_args(install_args, &accepted.lock)?;
    Ok(accepted)
}
