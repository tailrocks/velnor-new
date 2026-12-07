// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{File, OpenOptions, TryLockError};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rustix::fs::OFlags;

fn lease_path(mirror: &Path) -> PathBuf {
    let mut path = mirror.as_os_str().to_owned();
    path.push(".lease");
    path.into()
}

fn open(mirror: &Path) -> Result<File> {
    let path = lease_path(mirror);
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .custom_flags(OFlags::NOFOLLOW.bits().cast_signed())
        .open(&path)
        .with_context(|| format!("open {}", path.display()))
}

pub(crate) struct Lease {
    _file: File,
}

impl Lease {
    pub(crate) fn shared_now(mirror: &Path) -> Result<Self> {
        let file = open(mirror)?;
        file.lock_shared()
            .with_context(|| format!("lock {}", lease_path(mirror).display()))?;
        Ok(Self { _file: file })
    }

    pub(crate) async fn shared(mirror: &Path) -> Result<Self> {
        let mirror = mirror.to_owned();
        tokio::task::spawn_blocking(move || Self::shared_now(&mirror))
            .await
            .context("wait for the mirror lease")?
    }
}

pub(super) fn try_exclusive(mirror: &Path) -> Result<Option<File>> {
    let file = open(mirror)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => {
            Err(error).with_context(|| format!("lock {}", lease_path(mirror).display()))
        }
    }
}
