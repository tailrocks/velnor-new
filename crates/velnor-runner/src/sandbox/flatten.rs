// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::CString;
use std::fmt;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use rustix::fs::{
    AtFlags, CWD, Dir, FileType, Mode, RenameFlags, fstat, fstatfs, openat, renameat_with, statat,
    unlinkat,
};
use rustix::io::Errno;

use super::tree::directory_flags;

const BATCH: usize = 512;
const BTRFS: &str = "/usr/bin/btrfs";
const BTRFS_MAGIC: i128 = 0x9123_683e;
const SUBVOLUME_ROOT_INODE: u64 = 256;
pub(super) const MAX_SUBVOLUMES: usize = 64;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Wedged {
    OtherDevice(String),
    NotEmpty(String),
    Mounted(String),
    MountTable,
    Subvolume(String),
}

impl fmt::Display for Wedged {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OtherDevice(name) => write!(formatter, "{name} is on another device"),
            Self::NotEmpty(name) => write!(formatter, "{name} cannot be emptied"),
            Self::Mounted(name) => write!(formatter, "{name} has a mount at or below it"),
            Self::MountTable => formatter.write_str("the mount table cannot be read"),
            Self::Subvolume(name) => {
                write!(formatter, "{name} is a subvolume that cannot be removed")
            }
        }
    }
}

impl std::error::Error for Wedged {}

enum Entry {
    File,
    Directory,
    Subvolume,
}

struct Flattening {
    top: OwnedFd,
    device: i128,
    next: u64,
    subvolumes: usize,
}

fn lossy(name: &CString) -> String {
    name.to_string_lossy().into_owned()
}

fn skipped(name: &std::ffi::CStr) -> bool {
    matches!(name.to_bytes(), b"." | b"..")
}

fn clear_read_only(subvolume: &OwnedFd, name: &CString) -> Result<()> {
    let path = format!("/proc/{}/fd/{}", std::process::id(), subvolume.as_raw_fd());
    let mut command = Command::new(BTRFS);
    command
        .args(["property", "set", "-ts"])
        .arg(&path)
        .args(["ro", "false"])
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    let mut child = crate::spawn_lock::run(|| command.spawn())
        .with_context(|| format!("run btrfs for {}", lossy(name)))?;
    let cleared = child
        .wait()
        .with_context(|| format!("run btrfs for {}", lossy(name)))?;
    if cleared.success() {
        Ok(())
    } else {
        Err(Wedged::Subvolume(lossy(name)).into())
    }
}

impl Flattening {
    fn entry(&self, parent: &OwnedFd, name: &CString, listed: FileType) -> Result<Entry> {
        if listed != FileType::Directory && listed != FileType::Unknown {
            return Ok(Entry::File);
        }
        let stat = statat(parent, name.as_c_str(), AtFlags::SYMLINK_NOFOLLOW)
            .with_context(|| format!("inspect {}", lossy(name)))?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::Directory {
            return Ok(Entry::File);
        }
        if i128::from(stat.st_dev) == self.device {
            Ok(Entry::Directory)
        } else {
            Ok(Entry::Subvolume)
        }
    }

    fn lift(&mut self, parent: &OwnedFd, name: &CString) -> Result<()> {
        loop {
            let target = CString::new(format!(".velnor-flat-{}", self.next))
                .context("name a flattened directory")?;
            self.next += 1;
            match renameat_with(
                parent,
                name.as_c_str(),
                &self.top,
                target.as_c_str(),
                RenameFlags::NOREPLACE,
            ) {
                Ok(()) => return Ok(()),
                Err(Errno::EXIST) => {}
                Err(error) => return Err(error).with_context(|| format!("lift {}", lossy(name))),
            }
        }
    }

    fn batch(directory: &OwnedFd) -> Result<Vec<(CString, FileType)>> {
        let mut entries = Dir::read_from(directory).context("list a directory")?;
        let mut batch = Vec::new();
        while batch.len() < BATCH {
            let Some(entry) = entries.read() else { break };
            let entry = entry.context("read a directory entry")?;
            if !skipped(entry.file_name()) {
                batch.push((entry.file_name().to_owned(), entry.file_type()));
            }
        }
        Ok(batch)
    }

    fn drain(&mut self, directory: &OwnedFd, is_top: bool) -> Result<()> {
        loop {
            let batch = Self::batch(directory)?;
            let complete = batch.len() < BATCH;
            let empty = batch.is_empty();
            for (name, kind) in batch {
                match self.entry(directory, &name, kind)? {
                    Entry::File => unlinkat(directory, name.as_c_str(), AtFlags::empty())
                        .with_context(|| format!("remove {}", lossy(&name)))?,
                    Entry::Subvolume => self.subvolume(directory, &name)?,
                    Entry::Directory if is_top => self.descend(&name)?,
                    Entry::Directory => self.lift(directory, &name)?,
                }
            }
            if empty || (complete && !is_top) {
                return Ok(());
            }
        }
    }

    fn descend(&mut self, name: &CString) -> Result<()> {
        let child = openat(&self.top, name.as_c_str(), directory_flags(), Mode::empty())
            .with_context(|| format!("open {}", lossy(name)))?;
        self.drain(&child, false)?;
        drop(child);
        remove_empty(&self.top, name)
    }

    fn subvolume(&mut self, parent: &OwnedFd, name: &CString) -> Result<()> {
        if self.subvolumes >= MAX_SUBVOLUMES {
            return Err(Wedged::Subvolume(lossy(name)).into());
        }
        self.subvolumes += 1;
        let child = openat(parent, name.as_c_str(), directory_flags(), Mode::empty())
            .with_context(|| format!("open {}", lossy(name)))?;
        let root = fstat(&child).with_context(|| format!("inspect {}", lossy(name)))?;
        let on_btrfs = fstatfs(&child)
            .with_context(|| format!("inspect {}", lossy(name)))
            .map(|status| i128::from(status.f_type) == BTRFS_MAGIC)?;
        if !on_btrfs || root.st_ino != SUBVOLUME_ROOT_INODE {
            return Err(Wedged::OtherDevice(lossy(name)).into());
        }
        clear_read_only(&child, name)?;
        self.subvolumes = Self::empty_top(child, self.subvolumes)?;
        remove_empty(parent, name)
    }

    fn empty_top(top: OwnedFd, subvolumes: usize) -> Result<usize> {
        let device = i128::from(fstat(&top).context("inspect the top directory")?.st_dev);
        let walk = openat(&top, ".", directory_flags(), Mode::empty())
            .context("reopen the top directory")?;
        let mut flattening = Self {
            top,
            device,
            next: 0,
            subvolumes,
        };
        flattening.drain(&walk, true)?;
        Ok(flattening.subvolumes)
    }
}

fn remove_empty(parent: &OwnedFd, name: &CString) -> Result<()> {
    match unlinkat(parent, name.as_c_str(), AtFlags::REMOVEDIR) {
        Ok(()) => Ok(()),
        Err(Errno::NOTEMPTY) => Err(Wedged::NotEmpty(lossy(name)).into()),
        Err(error) => Err(error).with_context(|| format!("remove {}", lossy(name))),
    }
}

pub(super) fn empty(root: &Path) -> Result<()> {
    let top = match openat(CWD, root, directory_flags(), Mode::empty()) {
        Ok(top) => top,
        Err(Errno::NOENT) => return Ok(()),
        Err(error) => return Err(error).with_context(|| format!("open {}", root.display())),
    };
    Flattening::empty_top(top, 0).map(drop)
}
