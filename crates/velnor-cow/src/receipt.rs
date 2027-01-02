// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use blake3::Hasher;
use rustix::fd::OwnedFd;
use rustix::fs::{
    AtFlags, CWD, Dir, FileType, Mode, OFlags, fsync, openat, readlinkat, renameat, statat,
    unlinkat,
};
use rustix::io::Errno;

use crate::error::CowError;

const MAGIC: [u8; 4] = *b"VNR3";
const VERSION: u32 = 3;
const CHECKSUM_LEN: usize = 32;
const HEADER_LEN: usize = 4 + 4 + 32 + 8;
const ENTRY_FIXED_LEN: usize = 1 + 4 + 8 + 4 + 32;
const MAX_RECEIPT_BYTES: u64 = 64 * 1024 * 1024;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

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

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&MAGIC);
        bytes.extend_from_slice(&VERSION.to_le_bytes());
        bytes.extend_from_slice(&self.root);
        bytes.extend_from_slice(&len_u64(self.entries.len()).to_le_bytes());
        for entry in &self.entries {
            bytes.push(entry.kind.code());
            bytes.extend_from_slice(&entry.mode.to_le_bytes());
            bytes.extend_from_slice(&entry.size.to_le_bytes());
            bytes.extend_from_slice(&len_u32(entry.path.len()).to_le_bytes());
            bytes.extend_from_slice(&entry.path);
            bytes.extend_from_slice(&entry.hash);
        }
        let checksum = blake3::hash(&bytes);
        bytes.extend_from_slice(checksum.as_bytes());
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, CowError> {
        if bytes.len() < HEADER_LEN + CHECKSUM_LEN {
            return Err(invalid("receipt is shorter than its header"));
        }
        let (body, checksum) = bytes.split_at(bytes.len() - CHECKSUM_LEN);
        if blake3::hash(body).as_bytes() != checksum {
            return Err(invalid("receipt checksum does not match"));
        }
        let mut reader = Reader::new(body);
        if reader.take(4)? != MAGIC {
            return Err(invalid("receipt magic is not VNR3"));
        }
        if reader.u32()? != VERSION {
            return Err(invalid("receipt version is not 3"));
        }
        let root = reader.array::<32>()?;
        let count = reader.u64()?;
        if count > len_u64(reader.remaining() / ENTRY_FIXED_LEN) {
            return Err(invalid("receipt declares more entries than it holds"));
        }
        let mut entries: Vec<ReceiptEntry> =
            Vec::with_capacity(usize::try_from(count).unwrap_or(0));
        for _ in 0..count {
            let entry = read_entry(&mut reader)?;
            if entries
                .last()
                .is_some_and(|previous| previous.path >= entry.path)
            {
                return Err(invalid("receipt entries are not strictly ordered"));
            }
            entries.push(entry);
        }
        if reader.remaining() != 0 {
            return Err(invalid("receipt has trailing bytes"));
        }
        if hash_entries(&entries) != root {
            return Err(invalid("receipt root hash does not match its entries"));
        }
        Ok(Self { entries, root })
    }

    pub fn write_atomic(&self, path: &Path) -> Result<(), CowError> {
        let name = path.file_name().ok_or_else(|| {
            CowError::io(
                path,
                io::Error::new(io::ErrorKind::InvalidInput, "receipt path has no file name"),
            )
        })?;
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let dir = openat(
            CWD,
            parent,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| CowError::io(path, error))?;
        let temp = temp_name(name.as_bytes());
        let temp = cstring(&temp).map_err(|error| CowError::io(path, error))?;
        let name = cstring(name.as_bytes()).map_err(|error| CowError::io(path, error))?;
        let bytes = self.encode();
        if let Err(error) = write_new(&dir, &temp, &bytes) {
            let _ = unlinkat(&dir, temp.as_c_str(), AtFlags::empty());
            return Err(CowError::io(path, error));
        }
        if let Err(error) = renameat(&dir, temp.as_c_str(), &dir, name.as_c_str()) {
            let _ = unlinkat(&dir, temp.as_c_str(), AtFlags::empty());
            return Err(CowError::io(path, error));
        }
        match fsync(&dir) {
            Ok(()) | Err(Errno::INVAL) => Ok(()),
            Err(error) => Err(CowError::io(path, error)),
        }
    }

    pub fn read(path: &Path) -> Result<Self, CowError> {
        let fd = openat(
            CWD,
            path,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| CowError::io(path, error))?;
        let mut bytes = Vec::new();
        File::from(fd)
            .take(MAX_RECEIPT_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| CowError::io(path, error))?;
        if len_u64(bytes.len()) > MAX_RECEIPT_BYTES {
            return Err(CowError::InvalidReceipt {
                message: format!(
                    "{}: receipt exceeds {MAX_RECEIPT_BYTES} bytes",
                    path.display()
                ),
            });
        }
        Self::decode(&bytes).map_err(|error| match error {
            CowError::InvalidReceipt { message } => CowError::InvalidReceipt {
                message: format!("{}: {message}", path.display()),
            },
            other => other,
        })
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
        let mode = u32::from(Mode::from_raw_mode(stat.st_mode).bits());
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

fn hash_file(dir: &OwnedFd, name: &std::ffi::CStr, display: &Path) -> Result<[u8; 32], CowError> {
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

fn read_entry(reader: &mut Reader<'_>) -> Result<ReceiptEntry, CowError> {
    let kind = EntryKind::from_code(reader.u8()?).ok_or_else(|| invalid("unknown entry kind"))?;
    let mode = reader.u32()?;
    let size = reader.u64()?;
    let path_len = reader.u32()?;
    let path = reader
        .take(usize::try_from(path_len).unwrap_or(usize::MAX))?
        .to_vec();
    if !valid_path(&path) {
        return Err(invalid(
            "receipt entry path is not a normalized relative path",
        ));
    }
    let hash = reader.array::<32>()?;
    Ok(ReceiptEntry {
        path,
        kind,
        mode,
        size,
        hash,
    })
}

fn valid_path(path: &[u8]) -> bool {
    if path.is_empty() || path.contains(&0) || path[0] == b'/' || path[path.len() - 1] == b'/' {
        return false;
    }
    path.split(|byte| *byte == b'/')
        .all(|part| !part.is_empty() && part != b"." && part != b"..")
}

fn hash_entries(entries: &[ReceiptEntry]) -> [u8; 32] {
    let mut hasher = Hasher::new();
    hasher.update(&len_u64(entries.len()).to_le_bytes());
    for entry in entries {
        hasher.update(&[entry.kind.code()]);
        hasher.update(&entry.mode.to_le_bytes());
        hasher.update(&entry.size.to_le_bytes());
        hasher.update(&len_u64(entry.path.len()).to_le_bytes());
        hasher.update(&entry.path);
        hasher.update(&entry.hash);
    }
    *hasher.finalize().as_bytes()
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len() - self.at
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], CowError> {
        if len > self.remaining() {
            return Err(invalid("receipt is truncated"));
        }
        let slice = &self.bytes[self.at..self.at + len];
        self.at += len;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], CowError> {
        let slice = self.take(N)?;
        let mut array = [0; N];
        array.copy_from_slice(slice);
        Ok(array)
    }

    fn u8(&mut self) -> Result<u8, CowError> {
        Ok(self.array::<1>()?[0])
    }

    fn u32(&mut self) -> Result<u32, CowError> {
        Ok(u32::from_le_bytes(self.array::<4>()?))
    }

    fn u64(&mut self) -> Result<u64, CowError> {
        Ok(u64::from_le_bytes(self.array::<8>()?))
    }
}

fn write_new(dir: &OwnedFd, name: &CString, bytes: &[u8]) -> io::Result<()> {
    let fd = openat(
        dir,
        name.as_c_str(),
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )?;
    let mut file = File::from(fd);
    file.write_all(bytes)?;
    file.sync_all()
}

fn temp_name(name: &[u8]) -> Vec<u8> {
    let serial = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut temp = Vec::with_capacity(name.len() + 40);
    temp.push(b'.');
    temp.extend_from_slice(name);
    temp.extend_from_slice(format!(".tmp.{}.{serial}", std::process::id()).as_bytes());
    temp
}

fn cstring(bytes: &[u8]) -> io::Result<CString> {
    CString::new(bytes).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "interior NUL"))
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

fn len_u32(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

fn len_u64(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

fn invalid(message: impl Into<String>) -> CowError {
    CowError::InvalidReceipt {
        message: message.into(),
    }
}
