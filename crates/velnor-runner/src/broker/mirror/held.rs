// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{File, OpenOptions, TryLockError};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use rustix::fs::OFlags;
use rustix::io::Errno;

#[derive(Clone)]
pub(super) struct Held(Arc<File>);

impl Held {
    pub(super) async fn acquire(path: &Path) -> Result<Self> {
        let file = repair_entry(path.to_owned(), open_entry).await?;
        lock_entry(path, file).await
    }

    pub(super) fn file(&self) -> Arc<File> {
        Arc::clone(&self.0)
    }

    pub(super) async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T> {
        let held = self.clone();
        tokio::task::spawn_blocking(move || {
            let done = work();
            drop(held);
            done
        })
        .await
        .context("wait for the mirror cleanup")
    }
}

async fn repair_entry(
    path: PathBuf,
    operation: impl FnOnce(&Path) -> Result<File> + Send + 'static,
) -> Result<File> {
    tokio::task::spawn_blocking(move || {
        let _directory = lock_directory(&path)?;
        operation(&path)
    })
    .await
    .context("wait for the mirror lock entry")?
}

fn open_entry(path: &Path) -> Result<File> {
    let mut attempts = 0;
    loop {
        match std::fs::symlink_metadata(path) {
            Ok(meta) if !meta.is_file() => super::remove_entry_sync(path)?,
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("inspect {}", path.display()));
            }
        }
        match OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .custom_flags(
                (OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC)
                    .bits()
                    .cast_signed(),
            )
            .open(path)
        {
            Ok(file) => {
                let meta = file
                    .metadata()
                    .with_context(|| format!("inspect {}", path.display()))?;
                if !meta.is_file() {
                    bail!("mirror lock {} is not a regular file", path.display());
                }
                return Ok(file);
            }
            Err(error)
                if attempts < 2
                    && matches!(error.raw_os_error(), Some(code) if code == Errno::LOOP.raw_os_error() || code == Errno::ISDIR.raw_os_error()) =>
            {
                attempts += 1;
                super::remove_entry_sync(path)?;
            }
            Err(error) => {
                return Err(error).with_context(|| format!("open {}", path.display()));
            }
        }
    }
}

async fn lock_entry(path: &Path, file: File) -> Result<Held> {
    let mut backoff = Duration::from_millis(5);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Held(Arc::new(file))),
            Err(TryLockError::WouldBlock) => {
                #[cfg(feature = "test-support")]
                announce_lock_wait();
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_millis(100));
            }
            Err(TryLockError::Error(error)) => {
                return Err(error).with_context(|| format!("lock {}", path.display()));
            }
        }
    }
}

fn lock_directory(path: &Path) -> Result<File> {
    let parent = path
        .parent()
        .with_context(|| format!("find the directory of {}", path.display()))?;
    let directory = File::open(parent).with_context(|| format!("open {}", parent.display()))?;
    directory
        .lock()
        .with_context(|| format!("lock {}", parent.display()))?;
    Ok(directory)
}

#[cfg(feature = "test-support")]
fn announce_lock_wait() {
    if let Some(marker) = std::env::var_os("VELNOR_TEST_LOCK_WAIT_MARKER") {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(marker)
            .ok();
    }
}

#[cfg(test)]
mod tests;
