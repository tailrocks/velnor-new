// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::io::{self, Cursor, Read};

use flate2::bufread::GzDecoder;
use velnor_release::ReleaseTarget;

use crate::image_candidate::tar::{Kind, TarError, TarReader};

const OWNER_EXECUTE: u64 = 0o100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub sums: u64,
    pub download: u64,
    pub expanded: u64,
    pub binary: u64,
}

impl Limits {
    pub const RELEASE: Self = Self {
        sums: 1 << 20,
        download: 256 << 20,
        expanded: 1 << 30,
        binary: 512 << 20,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveError {
    Gzip,
    TrailingStream,
    Malformed,
    DownloadTooLarge,
    ExpandedTooLarge,
    BinaryTooLarge,
    UnsafePath,
    UnsupportedMember,
    Duplicate,
    Collision,
    MissingBinary,
    MissingInfoPlist,
    InvalidDmg,
    NotExecutable,
}

struct Counted<R> {
    inner: R,
    read: u64,
    limit: u64,
    exceeded: bool,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.read += count as u64;
        if self.read > self.limit {
            self.exceeded = true;
            return Err(io::Error::other("expanded size limit"));
        }
        Ok(count)
    }
}

pub fn check(
    bytes: &[u8],
    bin: &str,
    target: ReleaseTarget,
    limits: &Limits,
) -> Result<Vec<u8>, ArchiveError> {
    let mut cursor = Cursor::new(bytes);
    let mut counted = Counted {
        inner: GzDecoder::new(&mut cursor),
        read: 0,
        limit: limits.expanded,
        exceeded: false,
    };
    let scanned = scan(&mut counted, bin, target, limits);
    let outcome = match scanned {
        Ok(binary) => io::copy(&mut counted, &mut io::sink())
            .map(|_| binary)
            .map_err(|_| ArchiveError::Gzip),
        Err(error) => Err(error),
    };
    let exceeded = counted.exceeded;
    drop(counted);
    if exceeded {
        return Err(ArchiveError::ExpandedTooLarge);
    }
    let binary = outcome?;
    if cursor.position() != bytes.len() as u64 {
        return Err(ArchiveError::TrailingStream);
    }
    Ok(binary)
}

fn scan(
    reader: impl Read,
    bin: &str,
    target: ReleaseTarget,
    limits: &Limits,
) -> Result<Vec<u8>, ArchiveError> {
    let mut tar = TarReader::new(reader);
    let mut paths = Paths::new(target.is_macos());
    let mut binary = None;
    while let Some(entry) = tar.next_entry().map_err(|error| tar_error(&error))? {
        let name = portable(&entry.name)?;
        match entry.kind {
            Kind::Other => return Err(ArchiveError::UnsupportedMember),
            Kind::Dir => paths.directory(&name)?,
            Kind::File => {
                paths.file(&name)?;
                if name == bin {
                    if entry.size > limits.binary {
                        return Err(ArchiveError::BinaryTooLarge);
                    }
                    if entry.mode & OWNER_EXECUTE == 0 {
                        return Err(ArchiveError::NotExecutable);
                    }
                    let mut data = Vec::new();
                    tar.read_data(&mut |chunk| data.extend_from_slice(chunk))
                        .map_err(|error| tar_error(&error))?;
                    binary = Some(data);
                }
            }
        }
    }
    binary.ok_or(ArchiveError::MissingBinary)
}

fn tar_error(error: &TarError) -> ArchiveError {
    match error {
        TarError::Io(_) => ArchiveError::Gzip,
        TarError::Format(_)
        | TarError::ExtensionSize
        | TarError::ExtensionTotal
        | TarError::MemberSize => ArchiveError::Malformed,
    }
}

fn portable(name: &[u8]) -> Result<String, ArchiveError> {
    let text = std::str::from_utf8(name).map_err(|_| ArchiveError::UnsafePath)?;
    let plain = !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'/' | b'-'))
        && text.split('/').all(|part| !matches!(part, "" | "." | ".."));
    if plain {
        Ok(text.to_owned())
    } else {
        Err(ArchiveError::UnsafePath)
    }
}

pub(super) struct Paths {
    case_insensitive: bool,
    files: BTreeMap<String, String>,
    directories: BTreeMap<String, String>,
}

impl Paths {
    pub(super) fn new(case_insensitive: bool) -> Self {
        Self {
            case_insensitive,
            files: BTreeMap::new(),
            directories: BTreeMap::new(),
        }
    }

    fn key(&self, path: &str) -> String {
        if self.case_insensitive {
            path.to_ascii_lowercase()
        } else {
            path.to_owned()
        }
    }

    fn parents(&mut self, path: &str) -> Result<(), ArchiveError> {
        let mut end = 0;
        while let Some(slash) = path[end..].find('/') {
            end += slash;
            let raw_parent = &path[..end];
            let parent = self.key(raw_parent);
            if self.files.contains_key(&parent) {
                return Err(ArchiveError::Collision);
            }
            if self.case_insensitive
                && self
                    .directories
                    .get(&parent)
                    .is_some_and(|known| known != raw_parent)
            {
                return Err(ArchiveError::Collision);
            }
            self.directories.insert(parent, raw_parent.to_owned());
            end += 1;
        }
        Ok(())
    }

    pub(super) fn file(&mut self, path: &str) -> Result<(), ArchiveError> {
        let key = self.key(path);
        if let Some(known) = self.files.get(&key) {
            return Err(if known == path {
                ArchiveError::Duplicate
            } else {
                ArchiveError::Collision
            });
        }
        if self.directories.contains_key(&key) {
            return Err(ArchiveError::Collision);
        }
        self.parents(path)?;
        self.files.insert(key, path.to_owned());
        Ok(())
    }

    pub(super) fn directory(&mut self, path: &str) -> Result<(), ArchiveError> {
        let key = self.key(path);
        if self.files.contains_key(&key) {
            return Err(ArchiveError::Collision);
        }
        if self.case_insensitive
            && self
                .directories
                .get(&key)
                .is_some_and(|known| known != path)
        {
            return Err(ArchiveError::Collision);
        }
        self.parents(path)?;
        self.directories.insert(key, path.to_owned());
        Ok(())
    }
}
