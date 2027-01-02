// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use super::mise_mbx::CargoRoute;
use crate::broker::TrustedFacts;
use crate::broker::mirror_path;
use crate::broker::odb::{self, TreeFile};
use crate::exec::ExecError;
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

fn missing_regular(name: &str) -> ExecError {
    invalid(format!(
        "mise policy: {name} is missing from the trusted commit or is not a regular file"
    ))
}

fn unreadable() -> ExecError {
    invalid("mise policy: the trusted commit cannot be read from the mirror")
}

fn utf8(name: &str, bytes: Vec<u8>) -> Result<String, ExecError> {
    String::from_utf8(bytes)
        .map_err(|_| invalid(format!("{name} in the trusted commit is not valid UTF-8")))
}

fn optional(mirror: &Path, sha: &str, name: &str) -> Result<Option<String>, ExecError> {
    match odb::read_root_file(mirror, sha, name) {
        TreeFile::Missing => Ok(None),
        TreeFile::Blob(bytes) => utf8(name, bytes).map(Some),
        TreeFile::NotRegular => Err(missing_regular(name)),
        TreeFile::Unreadable => Err(unreadable()),
    }
}

fn required(mirror: &Path, sha: &str, name: &str) -> Result<String, ExecError> {
    match odb::read_root_file(mirror, sha, name) {
        TreeFile::Blob(bytes) => utf8(name, bytes),
        TreeFile::Missing | TreeFile::NotRegular => Err(missing_regular(name)),
        TreeFile::Unreadable => Err(unreadable()),
    }
}

fn mirror(facts: &TrustedFacts) -> Result<std::path::PathBuf, ExecError> {
    mirror_path(&store_root(), facts).map_err(|error| invalid(format!("{error:#}")))
}

pub(super) fn read_key_files_at(mirror: &Path, sha: &str) -> Result<KeyFiles, ExecError> {
    Ok(KeyFiles {
        lock: optional(mirror, sha, LOCK)?,
        rust_toolchain: optional(mirror, sha, RUST_TOOLCHAIN)?,
    })
}

pub(super) fn read_key_files(facts: &TrustedFacts) -> Result<KeyFiles, ExecError> {
    let mirror = mirror(facts)?;
    read_key_files_at(&mirror, facts.sha.as_str())
}

pub(super) fn read_committed_at(mirror: &Path, sha: &str) -> Result<AcceptedConfig, ExecError> {
    Ok(AcceptedConfig {
        config: required(mirror, sha, CONFIG)?,
        lock: required(mirror, sha, LOCK)?,
        route: CargoRoute::Plain,
    })
}

pub(super) fn read_committed(facts: &TrustedFacts) -> Result<AcceptedConfig, ExecError> {
    let mirror = mirror(facts)?;
    read_committed_at(&mirror, facts.sha.as_str())
}
