// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::crates_mirror_mode::{self as mode, Proof};

#[allow(dead_code)]
pub(super) mod audit;

const ENV: &str = "VELNOR_CARGO_RECEIPT";
const LIMIT: u64 = 32768;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Observation {
    pub(super) config: PathBuf,
    pub(super) config_digest: String,
    pub(super) helper_digest: String,
    pub(super) cwd: PathBuf,
    pub(super) cargo_home: PathBuf,
    pub(super) args: Vec<String>,
}

#[allow(dead_code)]
pub(super) struct Slot(PathBuf);

#[allow(dead_code)]
impl Slot {
    pub(super) fn start(parent: &Path) -> Option<Self> {
        for sequence in 0..128 {
            let path = parent.join(format!(".velnor-receipt-{}-{sequence}", std::process::id()));
            match std::fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Some(Self(std::fs::canonicalize(path).ok()?)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => return None,
            }
        }
        None
    }

    pub(super) fn authorize(&self, command: &mut Command) {
        authorize_path(command, &self.0);
    }

    pub(super) fn finish(self) -> Option<Observation> {
        finish_path(&self.0)
    }
}

fn authorize_path(command: &mut Command, path: &Path) {
    command.env(ENV, path);
}

fn finish_path(path: &Path) -> Option<Observation> {
    let entries = std::fs::read_dir(path)
        .ok()?
        .map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect::<Option<std::collections::BTreeSet<_>>>()?;
    if entries
        != ["claim".to_owned(), "result".to_owned()]
            .into_iter()
            .collect()
        || !std::fs::symlink_metadata(path.join("result"))
            .ok()?
            .file_type()
            .is_file()
    {
        return None;
    }
    let mut data = Vec::new();
    std::fs::File::open(path.join("result"))
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() as u64 > LIMIT {
        return None;
    }
    serde_json::from_slice(&data).ok()
}

impl Drop for Slot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) struct Pending {
    directory: PathBuf,
    before: Proof,
    observation: Observation,
}

pub(super) fn begin(
    wrapper: &Path,
    config: Option<&std::ffi::OsStr>,
    disabled: bool,
    args: &[OsString],
) -> Option<Pending> {
    let directory = PathBuf::from(std::env::var_os(ENV)?);
    if std::env::var_os("CARGO_MANIFEST_DIR").is_some() || !directory.is_absolute() {
        return None;
    }
    let claim = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(directory.join("claim"));
    if claim.is_err() {
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(directory.join("duplicate"));
        return None;
    }
    if args.iter().any(|arg| {
        arg.to_str().is_none_or(|arg| {
            arg == "--config"
                || arg.starts_with("--config=")
                || arg == "-C"
                || arg.starts_with("-C")
        })
    }) {
        return None;
    }
    let (_, subcommand) = super::crates_mirror_mbx::subcommand(args)?;
    if !matches!(
        subcommand,
        "build" | "b" | "check" | "c" | "clippy" | "test" | "t" | "doc" | "d" | "rustc" | "rustdoc"
    ) {
        return None;
    }
    let args: Vec<String> = args
        .iter()
        .map(|arg| arg.to_str().map(str::to_owned))
        .collect::<Option<_>>()?;
    if args.iter().map(String::len).sum::<usize>() > 16384 || args.len() > 256 {
        return None;
    }
    let (cwd, cargo_home) = context()?;
    let helper = std::env::current_exe().ok()?;
    let before = mode::proof(Some(wrapper), &helper, config, disabled)?;
    let Proof::Managed {
        config,
        config_digest,
        helper_digest,
    } = &before
    else {
        return None;
    };
    let observation = Observation {
        config: config.clone(),
        config_digest: config_digest.clone(),
        helper_digest: helper_digest.clone(),
        cwd,
        cargo_home,
        args,
    };
    Some(Pending {
        directory,
        before,
        observation,
    })
}

fn context() -> Option<(PathBuf, PathBuf)> {
    let cwd = std::fs::canonicalize(std::env::current_dir().ok()?).ok()?;
    let home = std::env::var_os("CARGO_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cargo")))?;
    let cargo_home = std::fs::canonicalize(if home.is_absolute() {
        home
    } else {
        cwd.join(home)
    })
    .ok()?;
    Some((cwd, cargo_home))
}

impl Pending {
    pub(super) fn complete(
        self,
        wrapper: &Path,
        config: Option<&std::ffi::OsStr>,
        disabled: bool,
        success: bool,
    ) {
        if !success
            || context().as_ref()
                != Some(&(
                    self.observation.cwd.clone(),
                    self.observation.cargo_home.clone(),
                ))
            || std::env::current_exe()
                .ok()
                .and_then(|helper| mode::proof(Some(wrapper), &helper, config, disabled))
                .as_ref()
                != Some(&self.before)
        {
            return;
        }
        let Ok(bytes) = serde_json::to_vec(&self.observation) else {
            return;
        };
        if bytes.len() as u64 > LIMIT {
            return;
        }
        let staged = self.directory.join("staged");
        let result = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&staged)
            .and_then(|mut file| file.write_all(&bytes))
            .and_then(|()| std::fs::rename(staged, self.directory.join("result")));
        let _ = result;
    }
}

pub(super) fn strip(command: &mut Command) {
    command.env_remove(ENV);
}
