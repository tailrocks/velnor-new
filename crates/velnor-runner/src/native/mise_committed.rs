// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use super::git;
use super::mise_mbx::CargoRoute;
use crate::broker::{TrustedFacts, mirror_path};
use crate::exec::{ExecError, StepContext};
use crate::store::store_root;

pub(super) const CONFIG: &str = "mise.toml";
pub(super) const LOCK: &str = "mise.lock";
const RUST_TOOLCHAIN: &str = "rust-toolchain.toml";

fn invalid(message: impl Into<String>) -> ExecError {
    ExecError::Invalid(message.into())
}

pub(super) struct AcceptedConfig {
    pub(super) config: String,
    pub(super) lock: String,
    pub(super) route: CargoRoute,
}

pub(super) struct KeyFiles {
    pub(super) lock: Option<String>,
    pub(super) rust_toolchain: Option<String>,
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
    Ok(AcceptedConfig {
        config: git::read_blob(ctx, &mirror, sha, CONFIG).await?,
        lock: git::read_blob(ctx, &mirror, sha, LOCK).await?,
        route: CargoRoute::Plain,
    })
}
