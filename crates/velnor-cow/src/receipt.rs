// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod codec;

use std::ffi::{CStr, OsStr};
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use blake3::Hasher;
use rustix::fd::OwnedFd;
use rustix::fs::{AtFlags, CWD, Dir, FileType, Mode, OFlags, openat, readlinkat, statat};

use crate::error::CowError;
use codec::{hash_entries, len_u64};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryKind {
    Directory,
    File,
    Symlink,
}

impl EntryKind {
    const fn code(self) -> u8 {
        match self {
            Self::Directory => 1,
            Self::File => 2,
            Self::Symlink => 3,
        }
    }

    fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Directory),
            2 => Some(Self::File),
            3 => Some(Self::Symlink),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptEntry {
    pub path: Vec<u8>,
    pub kind: EntryKind,
    pub mode: u32,
    pub size: u64,
    pub hash: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptV3 {
    entries: Vec<ReceiptEntry>,
    root: [u8; 32],
}

impl ReceiptV3 {
    pub fn of_tree(root: &Path) -> Result<Self, CowError> {
        let fd = openat(
            CWD,
            root,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| CowError::io(root, error))?;
        let mut entries = Vec::new();
        collect(&fd, &[], &mut entries, root)?;
        entries.sort_by(|left, right| left.path.cmp(&right.path));
        let hash = hash_entries(&entries);
        Ok(Self {
            entries,
            root: hash,
        })
    }

    #[must_use]
    pub fn root_hash(&self) -> [u8; 32] {
        self.root
    }

    #[must_use]
    pub fn root_hex(&self) -> String {
        blake3::Hash::from_bytes(self.root).to_hex().to_string()
    }

    #[must_use]
    pub fn entries(&self) -> &[ReceiptEntry] {
        &self.entries
    }

    pub fn verify_tree(&self, root: &Path) -> Result<(), CowError> {
        let actual = Self::of_tree(root)?;
        if actual == *self {
            Ok(())
        } else {
            Err(CowError::ReceiptMismatch {
                path: root.to_path_buf(),
            })
        }
    }
}

fn collect(
    dir: &OwnedFd,
    prefix: &[u8],
    entries: &mut Vec<ReceiptEntry>,
    root: &Path,
) -> Result<(), CowError> {
    let listing = Dir::read_from(dir).map_err(|error| CowError::io(root, error))?;
    for entry in listing {
        let entry = entry.map_err(|error| CowError::io(root, error))?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let path = child_path(prefix, name.to_bytes());
        let display = path_display(&path);
        let stat = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|error| CowError::io(&display, error))?;
        let mode = raw_mode_bits(Mode::from_raw_mode(stat.st_mode));
        match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => {
                entries.push(ReceiptEntry {
                    path: path.clone(),
                    kind: EntryKind::Directory,
                    mode,
                    size: 0,
                    hash: *blake3::hash(&[]).as_bytes(),
                });
                let child = openat(
                    dir,
                    name,
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(|error| CowError::io(&display, error))?;
                collect(&child, &path, entries, root)?;
            }
            FileType::RegularFile => {
                let hash = hash_file(dir, name, &display)?;
                entries.push(ReceiptEntry {
                    path,
                    kind: EntryKind::File,
                    mode,
                    size: stat.st_size.max(0).cast_unsigned(),
                    hash,
                });
            }
            FileType::Symlink => {
                let target = readlinkat(dir, name, Vec::new())
                    .map_err(|error| CowError::io(&display, error))?;
                entries.push(ReceiptEntry {
                    path,
                    kind: EntryKind::Symlink,
                    mode,
                    size: len_u64(target.as_bytes().len()),
                    hash: *blake3::hash(target.as_bytes()).as_bytes(),
                });
            }
            FileType::Socket => {}
            _ => return Err(CowError::UnsupportedEntry { path: display }),
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn raw_mode_bits(mode: Mode) -> u32 {
    u32::from(mode.bits())
}

#[cfg(not(target_os = "macos"))]
fn raw_mode_bits(mode: Mode) -> u32 {
    mode.bits()
}

fn hash_file(dir: &OwnedFd, name: &CStr, display: &Path) -> Result<[u8; 32], CowError> {
    let fd = openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|error| CowError::io(display, error))?;
    let mut hasher = Hasher::new();
    hasher
        .update_reader(File::from(fd))
        .map_err(|error| CowError::io(display, error))?;
    Ok(*hasher.finalize().as_bytes())
}

fn child_path(prefix: &[u8], name: &[u8]) -> Vec<u8> {
    let mut path = Vec::with_capacity(prefix.len() + name.len() + 1);
    path.extend_from_slice(prefix);
    if !prefix.is_empty() {
        path.push(b'/');
    }
    path.extend_from_slice(name);
    path
}

fn path_display(path: &[u8]) -> std::path::PathBuf {
    std::path::PathBuf::from(OsStr::from_bytes(path))
}

fn invalid(message: impl Into<String>) -> CowError {
    CowError::InvalidReceipt {
        message: message.into(),
    }
}
