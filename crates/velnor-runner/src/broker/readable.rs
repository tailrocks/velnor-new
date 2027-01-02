// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::DirBuilder;
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::cache::{CacheOwner, owner_hash, scope_dir};
use super::location::mirror_path;
use super::{Broker, Lease};

const PRIVATE: u32 = 0o700;
const PUBLIC: u32 = 0o755;

fn create_parent(mirror: &Path) -> Result<()> {
    if let Some(parent) = mirror.parent() {
        DirBuilder::new()
            .recursive(true)
            .mode(PRIVATE)
            .create(parent)
            .with_context(|| format!("create {}", parent.display()))?;
    }
    Ok(())
}

fn create_mirror(mirror: &Path) -> Result<()> {
    match DirBuilder::new().mode(PUBLIC).create(mirror) {
        Ok(()) => std::fs::set_permissions(mirror, std::fs::Permissions::from_mode(PUBLIC))
            .with_context(|| format!("set the mode of {}", mirror.display())),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error).with_context(|| format!("create {}", mirror.display())),
    }
}

impl Broker {
    pub(crate) fn read_only_dirs(&self) -> Result<Vec<PathBuf>> {
        if self.facts.is_fork_pull_request() {
            return Ok(Vec::new());
        }
        let mirror = mirror_path(&self.layout.root, &self.facts)?;
        create_parent(&mirror)?;
        let mut leased = self
            .leased
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if leased.is_none() {
            *leased = Some(Lease::shared_now(&mirror)?);
        }
        drop(leased);
        create_mirror(&mirror)?;
        let owner = CacheOwner::of(&self.facts);
        let mut dirs = vec![mirror];
        for scope in self.facts.cache_access().read {
            self.layout.open_scope_of(&owner, &scope)?;
            dirs.push(scope_dir(&self.layout.root, &owner, &scope));
        }
        let seeds = super::seed::owner_root(&self.layout.root, &owner_hash(&owner));
        DirBuilder::new()
            .recursive(true)
            .mode(PRIVATE)
            .create(&seeds)
            .with_context(|| format!("create {}", seeds.display()))?;
        std::fs::set_permissions(&seeds, std::fs::Permissions::from_mode(PUBLIC))
            .with_context(|| format!("set the mode of {}", seeds.display()))?;
        dirs.push(seeds);
        Ok(dirs)
    }
}
