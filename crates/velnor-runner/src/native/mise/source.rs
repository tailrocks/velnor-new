// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use rustix::fs::{FileType, OFlags, fstat};
use rustix::io::Errno;

use super::binary::nofollow::linked;
use super::binary::{BINARY, expected_digest, locate_binary};
use super::inputs::MiseInputs;
use super::isolation::StoreEnv;
use super::key::ToolsKey;
use super::readonly::require_read_only_store;
use super::store::JobStore;
use super::tools::{Tools, open_tools};
use crate::exec::ExecError;
use crate::job_path::PinnedTemp;

const READY: &str = ".ready";

pub(super) struct Homes {
    data: PathBuf,
    rustup: PathBuf,
    cargo: PathBuf,
}

fn data_dir(tools: &Path, key: &ToolsKey) -> PathBuf {
    tools.join(key.as_str()).join("data")
}

fn cargo_home(tools: &Path, key: &ToolsKey) -> PathBuf {
    tools.join(key.as_str()).join("cargo")
}

fn rustup_home(tools: &Path, key: &ToolsKey) -> PathBuf {
    tools.join(key.as_str()).join("rustup")
}

impl Homes {
    fn host(tools: &Path, key: &ToolsKey) -> Self {
        Self {
            data: data_dir(tools, key),
            rustup: rustup_home(tools, key),
            cargo: cargo_home(tools, key),
        }
    }

    fn job(home: &Path) -> Self {
        Self {
            data: home.join(".local/share/mise"),
            rustup: home.join(".rustup"),
            cargo: home.join(".cargo"),
        }
    }
}

fn store_env(temp: &PinnedTemp, binary: &Path, homes: Homes) -> StoreEnv {
    StoreEnv {
        bin: binary.parent().map_or_default(Path::to_path_buf),
        data: homes.data,
        shims: temp.path(OsStr::new("mise-shims")),
        cargo_home: homes.cargo,
        rustup_home: homes.rustup,
    }
}

pub(super) struct Install {
    pub(super) tools: PathBuf,
    pub(super) binary: PathBuf,
    pub(super) store: StoreEnv,
    pub(super) exports: Vec<(String, String)>,
}

impl Install {
    fn new(temp: &PinnedTemp, tools: &Path, binary: PathBuf, homes: Homes) -> Self {
        let store = store_env(temp, &binary, homes);
        let exports = vec![
            (
                "MISE_DATA_DIR".to_owned(),
                store.data.to_string_lossy().into_owned(),
            ),
            (
                "MISE_SHIMS_DIR".to_owned(),
                store.shims.to_string_lossy().into_owned(),
            ),
            (
                "MISE_CACHE_DIR".to_owned(),
                temp.path(OsStr::new("mise-cache"))
                    .to_string_lossy()
                    .into_owned(),
            ),
            ("MISE_AUTO_INSTALL".to_owned(), "false".to_owned()),
            (
                "MISE_CARGO_HOME".to_owned(),
                store.cargo_home.to_string_lossy().into_owned(),
            ),
            (
                "MISE_RUSTUP_HOME".to_owned(),
                store.rustup_home.to_string_lossy().into_owned(),
            ),
        ];
        Self {
            tools: tools.to_path_buf(),
            binary,
            store,
            exports,
        }
    }
}

impl Install {
    pub(super) async fn create_homes(&self, digest: String) -> Result<JobStore, ExecError> {
        let roots = [
            self.store.data.as_path(),
            self.store.rustup_home.as_path(),
            self.store.cargo_home.as_path(),
        ];
        JobStore::create(
            &job_home().await?,
            roots,
            &self.store.shims,
            &self.binary,
            digest,
        )
        .await
    }
}

pub(super) enum ToolsSource {
    Host(Install),
    Job(Install),
}

impl ToolsSource {
    pub(super) fn install(&self) -> &Install {
        match self {
            Self::Host(install) | Self::Job(install) => install,
        }
    }

    pub(super) async fn require_read_only(&self, first: bool) -> Result<(), ExecError> {
        match self {
            Self::Host(install) => {
                require_read_only_store(&install.tools, &install.store.directories(), first).await
            }
            Self::Job(_) => Ok(()),
        }
    }
}

fn host_ready(tools: Option<&Tools>, key: &ToolsKey) -> Result<bool, ExecError> {
    let Some(tools) = tools else {
        return Ok(false);
    };
    let relative = Path::new(key.as_str()).join(READY);
    let descriptor = match tools.open_below(&relative, OFlags::RDONLY | OFlags::NONBLOCK) {
        Ok(descriptor) => descriptor,
        Err(Errno::NOENT | Errno::LOOP | Errno::NOTDIR) => return Ok(false),
        Err(error) => {
            return Err(ExecError::io(
                format!("open {}", tools.real.join(&relative).display()),
                error.into(),
            ));
        }
    };
    let stats = fstat(&descriptor).map_err(|error| {
        ExecError::io(
            format!("stat {}", tools.real.join(&relative).display()),
            error.into(),
        )
    })?;
    Ok(FileType::from_raw_mode(stats.st_mode) == FileType::RegularFile)
}

const HOME_REFUSAL: &str = "mise policy: HOME must be an absolute directory below the root; tools cannot be installed into this job";

fn refused() -> ExecError {
    ExecError::Invalid(HOME_REFUSAL.to_owned())
}

fn normalize_home(given: &Path) -> Result<PathBuf, ExecError> {
    if !given.is_absolute() || given.components().any(|part| part == Component::ParentDir) {
        return Err(refused());
    }
    let home: PathBuf = given.components().collect();
    if !home
        .components()
        .any(|part| matches!(part, Component::Normal(_)))
    {
        return Err(refused());
    }
    Ok(home)
}

pub(super) async fn job_home() -> Result<PathBuf, ExecError> {
    let given = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(refused)?;
    let home = normalize_home(&given)?;
    match tokio::fs::symlink_metadata(&home).await {
        Ok(stats) if stats.is_dir() => Ok(home),
        Ok(stats) if stats.is_symlink() => Err(linked(&home)),
        _ => Err(refused()),
    }
}

async fn host_binary(
    opened: Option<&Tools>,
    key: &ToolsKey,
    inputs: &MiseInputs,
    expected: &str,
) -> Result<Option<PathBuf>, ExecError> {
    match opened {
        Some(tools) if host_ready(Some(tools), key)? => {
            locate_binary(inputs, expected, tools).await
        }
        _ => Ok(None),
    }
}

pub(super) async fn select(
    temp: &PinnedTemp,
    tools_root: &Path,
    key: &ToolsKey,
    inputs: &MiseInputs,
) -> Result<ToolsSource, ExecError> {
    let opened = open_tools(tools_root)?;
    let expected = expected_digest(&inputs.version)?;
    if let Some(binary) = host_binary(opened.as_ref(), key, inputs, &expected).await? {
        let homes = Homes::host(tools_root, key);
        let source = ToolsSource::Host(Install::new(temp, tools_root, binary, homes));
        source.require_read_only(true).await?;
        return Ok(source);
    }
    let home = job_home().await?;
    let binary = home
        .join(".local/share/velnor/mise")
        .join(&inputs.version)
        .join(BINARY);
    let homes = Homes::job(&home);
    Ok(ToolsSource::Job(Install::new(
        temp, tools_root, binary, homes,
    )))
}

#[cfg(test)]
mod ready_tests;
#[cfg(test)]
mod tests;
