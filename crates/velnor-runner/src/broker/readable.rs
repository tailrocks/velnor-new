// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::DirBuilder;
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::cache::{CacheOwner, scope_dir};
use super::location::mirror_path;
use super::{Broker, Lease};

const PRIVATE: u32 = 0o700;
const PUBLIC: u32 = 0o755;

fn create_mirror(mirror: &Path) -> Result<()> {
    if let Some(parent) = mirror.parent() {
        DirBuilder::new()
            .recursive(true)
            .mode(PRIVATE)
            .create(parent)
            .with_context(|| format!("create {}", parent.display()))?;
    }
    match DirBuilder::new().mode(PUBLIC).create(mirror) {
        Ok(()) => std::fs::set_permissions(mirror, std::fs::Permissions::from_mode(PUBLIC))
            .with_context(|| format!("set the mode of {}", mirror.display())),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error).with_context(|| format!("create {}", mirror.display())),
    }
}

impl Broker {
    pub(super) async fn lease_mirror(&self, held: &mut Option<Lease>) -> Result<()> {
        if held.is_none() {
            let mirror = mirror_path(&self.layout.root, &self.facts)?;
            *held = Some(Lease::shared(&mirror).await?);
        }
        Ok(())
    }

    pub(crate) fn read_only_dirs(&self) -> Result<Vec<PathBuf>> {
        if self.facts.is_fork_pull_request() {
            return Ok(Vec::new());
        }
        let mirror = mirror_path(&self.layout.root, &self.facts)?;
        create_mirror(&mirror)?;
        let owner = CacheOwner::of(&self.facts);
        let mut dirs = vec![mirror];
        for scope in self.facts.cache_access().read {
            self.layout.open_scope_of(&owner, &scope)?;
            dirs.push(scope_dir(&self.layout.root, &owner, &scope));
        }
        Ok(dirs)
    }
}
