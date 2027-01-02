// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::io::{self, Read, Seek as _, SeekFrom, Write as _};
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result, bail, ensure};
use flate2::read::GzDecoder;
use rustix::fs::{Mode, OFlags, openat};
use sha2::{Digest as _, Sha256};
use tar::Archive;

use super::DATA;
use crate::broker::safe_fs::open_regular;

pub(super) const TEMP: &str = "velnor-ci.tmp";
const BINARY: &str = "velnor-ci";
const CHUNK: usize = 1 << 16;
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

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn begin_entry(abort: &AtomicBool, seen: &mut usize) -> Result<()> {
    if abort.load(Ordering::Relaxed) {
        bail!("the tool extraction was aborted");
    }
    *seen += 1;
    ensure!(
        *seen <= MAX_ENTRIES,
        "the uploaded archive holds more than {MAX_ENTRIES} entries"
    );
    Ok(())
}

pub(super) fn extract(
    dir: &rustix::fd::OwnedFd,
    limit: u64,
    archive_sha: &str,
    abort: &AtomicBool,
) -> Result<String> {
    let mut archive_file = open_regular(dir.as_fd(), DATA).context("open the uploaded archive")?;
    archive_file
        .seek(SeekFrom::Start(0))
        .context("rewind the uploaded archive")?;
    let bounded = Bounded {
        inner: GzDecoder::new(archive_file),
        remaining: limit.saturating_add(MAX_OVERHEAD),
    };
    let mut archive = Archive::new(bounded);
    let entries = archive.entries().context("read the uploaded archive")?;
    let descriptor = openat(
        dir,
        TEMP,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_bits_truncate(0o600),
    )
    .context("create the extracted tool")?;
    let mut output = File::from(descriptor);
    let mut hasher = Sha256::new();
    let mut count = 0_usize;
    let mut seen_entries = 0_usize;
    let mut written_total = 0_u64;
    let mut buffer = vec![0_u8; CHUNK];
    for entry in entries {
        begin_entry(abort, &mut seen_entries)?;
        let mut entry = entry.context("read an archive member")?;
        let named = entry
            .path()
            .map(|path| path.as_os_str() == BINARY)
            .map_err(|error| anyhow::anyhow!("read an archive member path: {error}"))?;
        if !named {
            continue;
        }
        count += 1;
        if count > 1 {
            continue;
        }
        ensure!(
            entry.header().entry_type().is_file(),
            "{archive_sha} does not hold {BINARY} as a regular file"
        );
        let size = entry.size();
        ensure!(
            size <= limit,
            "{BINARY} in {archive_sha} is larger than {limit} bytes"
        );
        let mut remaining = size;
        while remaining > 0 {
            if abort.load(Ordering::Relaxed) {
                bail!("the tool extraction was aborted");
            }
            let want = usize::try_from(remaining.min(CHUNK as u64)).unwrap_or(CHUNK);
            let read = entry
                .read(&mut buffer[..want])
                .context("read the tool from the archive")?;
            if read == 0 {
                bail!("{BINARY} in {archive_sha} ended before its declared size");
            }
            output
                .write_all(&buffer[..read])
                .context("write the extracted tool")?;
            hasher.update(&buffer[..read]);
            remaining -= u64::try_from(read).unwrap_or(remaining);
            written_total += u64::try_from(read).unwrap_or(u64::MAX);
        }
        if written_total == 0 {
            bail!("{archive_sha} does not hold a non-empty {BINARY}");
        }
    }
    ensure!(
        count == 1,
        "{archive_sha} must hold exactly one {BINARY} member, found {count}"
    );
    output.flush().context("flush the extracted tool")?;
    Ok(hex(&hasher.finalize()))
}
