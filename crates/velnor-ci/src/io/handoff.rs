// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod api;
mod bundle;
mod hold;
mod install;
mod keygen;
mod open;
mod public_archives;
mod seal;
mod stage;
mod upload;
mod zip_index;

const MAX_ARCHIVE_ENTRIES: usize = 2;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::cli::SourcesCommand;
use crate::error::CiError;
use crate::github::Repo;
use crate::handoff_recipients::{Recipient, parse_recipients};

const STAGES: &str = "velnor-sources";

pub(super) fn run(command: &SourcesCommand) -> Result<String, CiError> {
    match command {
        SourcesCommand::Keygen(args) => keygen::run(args),
        SourcesCommand::Stage(args) => stage::run(args),
        SourcesCommand::Seal(args) => seal::run(args),
        SourcesCommand::Hold(args) => hold::run(args),
        SourcesCommand::Open(args) => open::run(args),
        SourcesCommand::Budget(args) => api::run_budget(args),
        SourcesCommand::Fetch(_) => Err(CiError::new("fetch is handled before the hand-off")),
    }
}

#[derive(Debug, Clone)]
pub(super) struct RunContext {
    pub(super) repo: Repo,
    pub(super) run_id: u64,
    pub(super) attempt: u32,
}

impl RunContext {
    pub(super) fn from_env() -> Result<Self, CiError> {
        let number = |name: &str| -> Result<u64, CiError> {
            required(name)?
                .parse()
                .map_err(|_| CiError::new(format!("{name} is not a number")))
        };
        Ok(Self {
            repo: Repo::parse(&required("GITHUB_REPOSITORY")?)?,
            run_id: number("GITHUB_RUN_ID")?,
            attempt: u32::try_from(number("GITHUB_RUN_ATTEMPT")?)
                .map_err(|_| CiError::new("GITHUB_RUN_ATTEMPT is out of range"))?,
        })
    }
}

pub(super) fn required(name: &str) -> Result<String, CiError> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| CiError::new(format!("{name} is not set")))
}

pub(super) fn recipients(name: &str, assets: usize) -> Result<Vec<Recipient>, CiError> {
    parse_recipients(&required(name)?, assets).map_err(|e| CiError::new(format!("{name}: {e}")))
}

pub(super) fn stage_directory(temp: &Path, job: &crate::handoff::JobKey) -> PathBuf {
    temp.join(STAGES).join(job.as_str())
}

pub(super) fn runner_temp() -> Result<PathBuf, CiError> {
    let temp = PathBuf::from(required("RUNNER_TEMP")?);
    if temp.is_absolute() && temp.is_dir() {
        Ok(temp)
    } else {
        Err(CiError::new(
            "RUNNER_TEMP is not an existing absolute directory",
        ))
    }
}

pub(super) fn cargo_home() -> Result<PathBuf, CiError> {
    match std::env::var_os("CARGO_HOME").filter(|home| !home.is_empty()) {
        Some(home) => Ok(PathBuf::from(home)),
        None => Ok(PathBuf::from(required("HOME")?).join(".cargo")),
    }
}

pub(super) fn now_epoch() -> i64 {
    super::now_seconds()
}

pub(super) fn unique(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!("{prefix}-{}-{nanos}", std::process::id())
}

pub(super) fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), CiError> {
    let partial = path.with_extension(unique("partial"));
    let fail = |e: std::io::Error| CiError::new(format!("cannot write {}: {e}", path.display()));
    fs::write(&partial, bytes)
        .and_then(|()| fs::rename(&partial, path))
        .map_err(|e| {
            drop(fs::remove_file(&partial));
            fail(e)
        })
}

pub(super) fn jitter() -> f64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    f64::from(nanos % 1_000) / 1_000.0
}
