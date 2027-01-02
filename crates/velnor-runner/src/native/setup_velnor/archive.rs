// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{File, Permissions};
use std::io::{self, Read, Seek as _, SeekFrom, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use flate2::read::GzDecoder;
use rustix::fs::{FileType, OFlags, fstat, open};
use sha2::{Digest as _, Sha256};
use tar::Archive;

use super::inputs::MAX_BYTES;

const BINARY: &str = "velnor-ci";
const CHUNK: usize = 1 << 16;
const CHUNK_U64: u64 = 1 << 16;
const MAX_ENTRIES: usize = 64;
const MAX_OVERHEAD: u64 = 16 * 1024 * 1024;

struct Bounded<R> {
    inner: R,
    remaining: u64,
}

impl<R: Read> Read for Bounded<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            let mut probe = [0_u8; 1];
            return match self.inner.read(&mut probe)? {
                0 => Ok(0),
                _ => Err(io::Error::other("the archive expands past its limit")),
            };
        }
        let cap = buffer
            .len()
            .min(usize::try_from(self.remaining).unwrap_or(usize::MAX));
        let read = self.inner.read(&mut buffer[..cap])?;
        self.remaining -= u64::try_from(read).unwrap_or(0);
        Ok(read)
    }
}

pub(super) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn sha256_reader(reader: &mut File) -> io::Result<String> {
    reader.seek(SeekFrom::Start(0))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; CHUNK];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    reader.seek(SeekFrom::Start(0))?;
    Ok(hex(&hasher.finalize()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ExtractFailure {
    Unreadable,
    Members(usize),
    NotRegular,
    Empty,
    TooLarge,
}

impl ExtractFailure {
    pub(super) fn message(self, archive: &str) -> String {
        match self {
            Self::Unreadable => {
                format!("extracting {BINARY} from {archive} failed. {BINARY} was not installed")
            }
            Self::Members(count) => format!(
                "{archive} must hold exactly one {BINARY} member, found {count}. {BINARY} was not installed"
            ),
            Self::NotRegular | Self::Empty => format!(
                "{archive} does not hold {BINARY} as a non-empty regular file. {BINARY} was not installed"
            ),
            Self::TooLarge => format!(
                "{BINARY} in {archive} is larger than {MAX_BYTES} bytes. {BINARY} was not installed"
            ),
        }
    }
}

pub(super) fn extract_member(archive: &File, dest_dir: &Path) -> Result<String, ExtractFailure> {
    let mut input = archive
        .try_clone()
        .map_err(|_| ExtractFailure::Unreadable)?;
    input
        .seek(SeekFrom::Start(0))
        .map_err(|_| ExtractFailure::Unreadable)?;
    let bounded = Bounded {
        inner: GzDecoder::new(input),
        remaining: MAX_BYTES.saturating_add(MAX_OVERHEAD),
    };
    let mut tar = Archive::new(bounded);
    let entries = tar.entries().map_err(|_| ExtractFailure::Unreadable)?;
    let dest = dest_dir.join(BINARY);
    let mut count = 0_usize;
    let mut seen_entries = 0_usize;
    let mut digest = None;
    for entry in entries {
        seen_entries += 1;
        if seen_entries > MAX_ENTRIES {
            return Err(ExtractFailure::Unreadable);
        }
        let mut entry = entry.map_err(|_| ExtractFailure::Unreadable)?;
        let named = entry
            .path()
            .map(|path| path.as_os_str() == BINARY)
            .map_err(|_| ExtractFailure::Unreadable)?;
        if !named {
            continue;
        }
        count += 1;
        if count > 1 {
            continue;
        }
        let size = entry.size();
        if !entry.header().entry_type().is_file() {
            return Err(ExtractFailure::NotRegular);
        }
        if size > MAX_BYTES {
            return Err(ExtractFailure::TooLarge);
        }
        let mut file = File::create(&dest).map_err(|_| ExtractFailure::Unreadable)?;
        let mut written_total = 0_u64;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0_u8; CHUNK];
        let mut remaining = size;
        while remaining > 0 {
            let want = usize::try_from(remaining.min(CHUNK_U64)).unwrap_or(CHUNK);
            let read = entry
                .read(&mut buffer[..want])
                .map_err(|_| ExtractFailure::Unreadable)?;
            if read == 0 {
                return Err(ExtractFailure::Unreadable);
            }
            file.write_all(&buffer[..read])
                .map_err(|_| ExtractFailure::Unreadable)?;
            hasher.update(&buffer[..read]);
            remaining -= u64::try_from(read).unwrap_or(remaining);
            written_total += u64::try_from(read).unwrap_or(u64::MAX);
            if written_total > MAX_BYTES {
                return Err(ExtractFailure::TooLarge);
            }
        }
        if written_total == 0 {
            return Err(ExtractFailure::Empty);
        }
        file.set_permissions(Permissions::from_mode(0o555))
            .map_err(|_| ExtractFailure::Unreadable)?;
        digest = Some(hex(&hasher.finalize()));
    }
    if count != 1 {
        return Err(ExtractFailure::Members(count));
    }
    digest.ok_or(ExtractFailure::Unreadable)
}

pub(super) fn open_archive_file(
    path: &Path,
    archive_name: &str,
    expected: &str,
) -> Result<File, String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|error| format!("the seed copy of {archive_name} is unavailable: {error}"))?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err(format!(
            "the seed copy of {archive_name} is not a regular file"
        ));
    }
    if meta.len() > MAX_BYTES {
        return Err(format!(
            "the seed copy of {archive_name} is larger than {MAX_BYTES} bytes"
        ));
    }
    let fd = open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
    )
    .map_err(|error| format!("open the seed copy of {archive_name}: {error}"))?;
    let stats =
        fstat(&fd).map_err(|error| format!("stat the seed copy of {archive_name}: {error}"))?;
    if FileType::from_raw_mode(stats.st_mode) != FileType::RegularFile {
        return Err(format!(
            "the seed copy of {archive_name} is not a regular file"
        ));
    }
    if stats.st_size.max(0).cast_unsigned() > MAX_BYTES {
        return Err(format!(
            "the seed copy of {archive_name} is larger than {MAX_BYTES} bytes"
        ));
    }
    let mut file = File::from(fd);
    let actual = sha256_reader(&mut file)
        .map_err(|error| format!("hash the seed copy of {archive_name}: {error}"))?;
    if actual == expected {
        Ok(file)
    } else {
        Err(format!(
            "the seed copy of {archive_name} has SHA-256 {actual}, not {expected}"
        ))
    }
}
