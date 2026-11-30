// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::super::NET_LOCK;
use super::NetError;

const BOOT_ID: &str = "/proc/sys/kernel/random/boot_id";
const FILE_PREFIX: &str = "net-stuck-";

fn stuck(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<NetError>(),
        Some(NetError::ToolStuck { .. })
    )
}

#[derive(Debug)]
pub(in crate::sandbox) struct Quarantine {
    directory: PathBuf,
    boot: String,
}

impl Quarantine {
    pub(in crate::sandbox) fn current() -> Result<Self> {
        let directory = Path::new(NET_LOCK)
            .parent()
            .context("the network lock has no directory")?
            .to_owned();
        let boot = std::fs::read_to_string(BOOT_ID).with_context(|| format!("read {BOOT_ID}"))?;
        Ok(Self::at(directory, boot.trim()))
    }

    pub(in crate::sandbox) fn at(directory: PathBuf, boot: &str) -> Self {
        Self {
            directory,
            boot: boot.to_owned(),
        }
    }

    fn file(&self, slot: u32) -> PathBuf {
        self.directory.join(format!("{FILE_PREFIX}{slot}"))
    }

    pub(in crate::sandbox) fn holds(&self, slot: u32) -> bool {
        std::fs::read_to_string(self.file(slot)).is_ok_and(|boot| boot.trim() == self.boot)
    }

    pub(in crate::sandbox) fn first_free(&self, taken: impl Fn(u32) -> bool) -> Option<u32> {
        (0..super::SLOTS).find(|slot| !taken(*slot) && !self.holds(*slot))
    }

    pub(in crate::sandbox) fn on_stuck<T>(&self, slot: u32, result: Result<T>) -> Result<T> {
        match result {
            Err(error) if stuck(&error) => match self.mark(slot) {
                Ok(()) => Err(error),
                Err(unrecorded) => Err(error.context(format!("{unrecorded:#}"))),
            },
            other => other,
        }
    }

    fn mark(&self, slot: u32) -> Result<()> {
        let file = self.file(slot);
        let staging = self.directory.join(format!(".{FILE_PREFIX}{slot}.tmp"));
        std::fs::write(&staging, &self.boot)
            .and_then(|()| std::fs::rename(&staging, &file))
            .with_context(|| format!("quarantine network slot {slot} in {}", file.display()))
    }
}
