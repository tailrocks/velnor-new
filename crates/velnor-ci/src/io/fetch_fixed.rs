// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::{OsStr, OsString};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::error::CiError;

use super::fetch::{Inherited, Trusted};

const BASE: &str = "/opt/rust";
const GROUP_AND_OTHER_WRITE: u32 = 0o022;

#[derive(Clone)]
pub(super) struct Fixed {
    base: PathBuf,
    owner: u32,
    ceiling: PathBuf,
}

pub(super) struct Located {
    pub(super) cargo: PathBuf,
    seal: Fixed,
    cargo_home: PathBuf,
    rustup_home: PathBuf,
}

impl Fixed {
    pub(super) fn system() -> Self {
        Self {
            base: BASE.into(),
            owner: 0,
            ceiling: "/".into(),
        }
    }

    pub(super) fn find(&self) -> Option<Located> {
        let cargo_home = self.base.join("cargo");
        let candidate = cargo_home.join("bin/cargo");
        let resolved = std::fs::canonicalize(&candidate).ok()?;
        let confined = std::fs::canonicalize(&self.base).ok()? == self.base
            && resolved.starts_with(&self.base);
        (confined
            && resolved.is_file()
            && !super::fetch_real_cargo::is_mise_front(&candidate, &resolved)
            && self.sealed(&candidate)
            && self.sealed(&resolved))
        .then(|| Located {
            cargo: candidate,
            seal: self.clone(),
            cargo_home,
            rustup_home: self.base.join("rustup"),
        })
    }

    fn sealed(&self, path: &Path) -> bool {
        path.ancestors()
            .take_while(|ancestor| ancestor.starts_with(&self.ceiling))
            .all(|ancestor| {
                std::fs::symlink_metadata(ancestor).is_ok_and(|meta| {
                    meta.uid() == self.owner
                        && (meta.file_type().is_symlink()
                            || meta.mode() & GROUP_AND_OTHER_WRITE == 0)
                })
            })
    }
}

impl Located {
    pub(super) fn seals(&self, path: &Path) -> bool {
        self.seal.sealed(path)
    }

    pub(super) fn serves(&self, token: bool, toolchain: Option<&OsStr>) -> bool {
        token || toolchain.is_none_or(|name| self.holds(name))
    }

    fn holds(&self, toolchain: &OsStr) -> bool {
        let name = toolchain.to_string_lossy();
        std::fs::read_dir(self.rustup_home.join("toolchains")).is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                let installed = entry.file_name().to_string_lossy().into_owned();
                installed == name
                    || installed
                        .strip_prefix(&*name)
                        .is_some_and(|rest| rest.starts_with('-'))
            })
        })
    }

    pub(super) fn roots(&self) -> [PathBuf; 2] {
        [self.cargo_home.clone(), self.rustup_home.clone()]
    }

    pub(super) fn adopt(&self, scratch: &Path) -> Inherited {
        Inherited {
            cargo_home: Some(OsString::from(scratch)),
            rustup_home: Some(OsString::from(&self.rustup_home)),
        }
    }
}

pub(super) fn cargo(
    fixed: Option<&Located>,
    trusted: &Trusted,
    home: &Path,
    search: &[PathBuf],
) -> Result<PathBuf, CiError> {
    if let Some(fixed) = fixed {
        return Ok(fixed.cargo.clone());
    }
    let mut search = search.to_vec();
    search.push(home.join(".cargo/bin"));
    trusted.program("cargo", &search, false)
}

pub(super) fn account_home(chosen: Option<&Path>) -> Result<PathBuf, CiError> {
    if let Some(chosen) = chosen {
        return Ok(chosen.to_path_buf());
    }
    nix::unistd::User::from_uid(nix::unistd::Uid::current())
        .ok()
        .flatten()
        .map(|user| user.dir)
        .filter(|dir| dir.is_absolute())
        .ok_or_else(|| CiError::new("cannot read the home directory of the runner account"))
}

#[cfg(test)]
#[path = "fetch_fixed_tests.rs"]
mod tests;
