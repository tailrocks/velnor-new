// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::CString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use blake3::Hasher;
use rustix::fd::OwnedFd;
use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags, fstat, fsync, openat, renameat, unlinkat};
use rustix::io::Errno;

use super::{EntryKind, ReceiptEntry, ReceiptV3, invalid};
use crate::error::CowError;

const MAGIC: [u8; 4] = *b"VNR3";
const VERSION: u32 = 3;
const CHECKSUM_LEN: usize = 32;
const HEADER_LEN: usize = 4 + 4 + 32 + 8;
const ENTRY_FIXED_LEN: usize = 1 + 4 + 8 + 4 + 32;
const MAX_RECEIPT_BYTES: u64 = 64 * 1024 * 1024;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

impl ReceiptV3 {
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
        if len_u64(bytes.len()) > MAX_RECEIPT_BYTES {
            return Err(invalid(format!(
                "receipt exceeds {MAX_RECEIPT_BYTES} bytes"
            )));
        }
        let fd = match open_new(&dir, &temp) {
            Ok(fd) => fd,
            Err(error) => return Err(CowError::io(path, error)),
        };
        if let Err(error) = write_and_sync(fd, &bytes) {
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
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| CowError::io(path, error))?;
        let opened = fstat(&fd).map_err(|error| CowError::io(path, error))?;
        if FileType::from_raw_mode(opened.st_mode) != FileType::RegularFile {
            return Err(CowError::io(
                path,
                io::Error::new(io::ErrorKind::InvalidInput, "receipt is not a regular file"),
            ));
        }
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

pub(super) fn hash_entries(entries: &[ReceiptEntry]) -> [u8; 32] {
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

fn open_new(dir: &OwnedFd, name: &CString) -> io::Result<OwnedFd> {
    Ok(openat(
        dir,
        name.as_c_str(),
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )?)
}

fn write_and_sync(fd: OwnedFd, bytes: &[u8]) -> io::Result<()> {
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

pub(super) fn len_u64(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

fn len_u32(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::Ordering;

    use super::{MAX_RECEIPT_BYTES, TEMP_COUNTER};
    use crate::error::CowError;
    use crate::receipt::{EntryKind, ReceiptEntry, ReceiptV3, codec::hash_entries};

    fn receipt(path_len: usize) -> ReceiptV3 {
        let entries = vec![ReceiptEntry {
            path: vec![b'a'; path_len],
            kind: EntryKind::File,
            mode: 0o644,
            size: 0,
            hash: [0; 32],
        }];
        let root = hash_entries(&entries);
        ReceiptV3 { entries, root }
    }

    #[test]
    fn write_atomic_caps_size_and_keeps_a_preexisting_temp_file() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let base = dir.path();
        let path = base.join("receipt.vnr3");

        let oversized = usize::try_from(MAX_RECEIPT_BYTES).unwrap_or(usize::MAX);
        let large = receipt(oversized);
        match large.write_atomic(&path) {
            Err(CowError::InvalidReceipt { .. }) => {}
            other => panic!("expected InvalidReceipt for an oversized receipt, got {other:?}"),
        }
        assert!(fs::symlink_metadata(&path).is_err());
        assert_eq!(fs::read_dir(base)?.count(), 0);

        let serial = TEMP_COUNTER.load(Ordering::Relaxed);
        let temp = base.join(format!(".receipt.vnr3.tmp.{}.{serial}", std::process::id()));
        fs::write(&temp, b"keep")?;
        let small = ReceiptV3 {
            entries: Vec::new(),
            root: hash_entries(&[]),
        };
        match small.write_atomic(&path) {
            Err(CowError::Io { .. }) => {}
            other => panic!("expected Io when the temp file exists, got {other:?}"),
        }
        assert_eq!(fs::read(&temp)?, b"keep");
        assert!(fs::symlink_metadata(&path).is_err());
        Ok(())
    }
}
