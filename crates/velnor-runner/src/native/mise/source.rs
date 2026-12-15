// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use rustix::fs::{FileType, Mode, OFlags, fstat};
use rustix::io::Errno;

use super::binary::nofollow::create_below;
use super::binary::{BINARY, expected_digest, locate_binary};
use super::inputs::MiseInputs;
use super::isolation::StoreEnv;
use super::key::ToolsKey;
use super::readonly::require_read_only_store;
use super::tools::{Tools, open_tools};
use crate::exec::{ExecError, StepContext};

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

fn store_env(ctx: &StepContext<'_>, binary: &Path, homes: Homes) -> StoreEnv {
    StoreEnv {
        bin: binary.parent().map_or_default(Path::to_path_buf),
        data: homes.data,
        shims: ctx.temp.join("mise-shims"),
        cargo_home: homes.cargo,
        rustup_home: homes.rustup,
    }
}

pub(super) struct Install {
    pub(super) tools: PathBuf,
    pub(super) binary: PathBuf,
    pub(super) store: StoreEnv,
    pub(super) exports: Vec<(String, String)>,
    pub(super) job: bool,
    pub(super) held: Vec<(PathBuf, OwnedFd)>,
}

impl Install {
    fn new(ctx: &StepContext<'_>, tools: &Path, binary: PathBuf, homes: Homes) -> Self {
        let store = store_env(ctx, &binary, homes);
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
                ctx.temp.join("mise-cache").to_string_lossy().into_owned(),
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
            job: false,
            held: Vec::new(),
        }
    }
}

impl Install {
    pub(super) async fn create_homes(&mut self) -> Result<(), ExecError> {
        let root = job_home().await?;
        let homes = [
            self.store.data.clone(),
            self.store.rustup_home.clone(),
            self.store.cargo_home.clone(),
        ];
        let mode = Mode::from_raw_mode(0o755);
        let mut opened = Vec::with_capacity(homes.len());
        for home in &homes {
            opened.push(create_below(&root, home, mode).await?);
        }
        for (home, descriptor) in homes.iter().zip(&opened) {
            super::binary::nofollow::refuse_escaping(descriptor, home, &homes).await?;
        }
        self.held = homes.into_iter().zip(opened).collect();
        Ok(())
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

pub(super) async fn job_home() -> Result<PathBuf, ExecError> {
    let refused = || {
        ExecError::Invalid(
            "mise policy: HOME is not an absolute directory; tools cannot be installed into this job"
                .to_owned(),
        )
    };
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .ok_or_else(refused)?;
    match tokio::fs::symlink_metadata(&home).await {
        Ok(stats) if stats.file_type().is_symlink() => Err(ExecError::Invalid(format!(
            "mise policy: {} is a link or not a directory; refusing to install through it",
            home.display()
        ))),
        Ok(stats) if stats.is_dir() => Ok(home),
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
    ctx: &mut StepContext<'_>,
    tools_root: &Path,
    key: &ToolsKey,
    inputs: &MiseInputs,
) -> Result<ToolsSource, ExecError> {
    let opened = open_tools(tools_root)?;
    let expected = expected_digest(&inputs.version)?;
    if let Some(binary) = host_binary(opened.as_ref(), key, inputs, &expected).await? {
        let homes = Homes::host(tools_root, key);
        let source = ToolsSource::Host(Install::new(ctx, tools_root, binary, homes));
        source.require_read_only(true).await?;
        return Ok(source);
    }
    let home = job_home().await?;
    let binary = home
        .join(".local/share/velnor/mise")
        .join(&inputs.version)
        .join(BINARY);
    let homes = Homes::job(&home);
    let mut install = Install::new(ctx, tools_root, binary, homes);
    install.job = true;
    Ok(ToolsSource::Job(install))
}

#[cfg(test)]
mod ready_tests;
#[cfg(test)]
mod tests;
