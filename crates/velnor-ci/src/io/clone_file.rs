// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io;
use std::path::Path;

#[derive(Debug, Default)]
pub(super) struct Clones {
    pub(super) cloned: u64,
    pub(super) copied: u64,
}

impl Clones {
    pub(super) fn file(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        if reflink(from, to).is_ok() {
            self.cloned += 1;
            return Ok(());
        }
        fs::copy(from, to)?;
        self.copied += 1;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn reflink(from: &Path, to: &Path) -> io::Result<()> {
    let source = fs::File::open(from)?;
    let target = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)?;
    let cloned = rustix::fs::ioctl_ficlone(&target, &source)
        .map_err(io::Error::from)
        .and_then(|()| target.set_permissions(source.metadata()?.permissions()));
    if cloned.is_err() {
        drop(fs::remove_file(to));
    }
    cloned
}

#[cfg(target_os = "macos")]
fn reflink(from: &Path, to: &Path) -> io::Result<()> {
    let source = fs::File::open(from)?;
    rustix::fs::fclonefileat(
        &source,
        rustix::fs::CWD,
        to,
        rustix::fs::CloneFlags::empty(),
    )
    .map_err(io::Error::from)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn reflink(_from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}
