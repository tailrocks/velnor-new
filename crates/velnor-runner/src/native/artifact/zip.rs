// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/protocol.rs

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use ring::digest::{Context as Sha256, SHA256};
use rustix::fs::{AtFlags, unlinkat};
use uuid::Uuid;

mod extract;

pub(super) use self::extract::install;

use super::mtime::dos_time;
use crate::job_path::JobRoots;
use zip::DateTime;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub(super) const MAX_DOWNLOAD_BYTES: u64 = 5 << 30;
const MAX_UPLOAD_BYTES: u64 = (1 << 32) - 1;
const MAX_MEMBERS: usize = 100_000;
const MAX_EXTRACTED_BYTES: u64 = 5 << 30;
const COMPRESSION_LEVEL: i64 = 6;
const BUFFER_BYTES: usize = 64 * 1024;

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

#[derive(Debug)]
pub(super) struct TempZip {
    directory: OwnedFd,
    name: OsString,
    file: File,
    shown: PathBuf,
}

impl TempZip {
    pub(super) fn new(roots: &JobRoots) -> Result<Self> {
        let temp = roots.temp_dir().map_err(anyhow::Error::new)?;
        let name = OsString::from(format!("velnor-artifact-{}.zip", Uuid::new_v4()));
        let shown = temp.path(&name);
        let file = temp
            .dir()
            .create_unique(&name)
            .with_context(|| format!("create {}", shown.display()))?;
        let directory = temp.into_handle();
        Ok(Self {
            directory,
            name,
            file,
            shown,
        })
    }

    pub(super) fn file(&self) -> Result<File> {
        let mut file = self.file.try_clone().context("open the artifact zip")?;
        file.seek(SeekFrom::Start(0))
            .context("rewind the artifact zip")?;
        Ok(file)
    }

    pub(super) fn path(&self) -> &Path {
        &self.shown
    }
}

impl Drop for TempZip {
    fn drop(&mut self) {
        let _ = unlinkat(&self.directory, &self.name, AtFlags::empty());
    }
}

#[derive(Debug)]
pub(super) struct Written {
    pub(super) size: u64,
    pub(super) sha256: String,
}

fn cancelled(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        bail!("the step was cancelled");
    }
    Ok(())
}

fn copy(reader: &mut impl Read, writer: &mut impl Write, stop: &AtomicBool) -> Result<u64> {
    let mut buffer = vec![0_u8; BUFFER_BYTES];
    let mut total = 0_u64;
    loop {
        cancelled(stop)?;
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok(total);
        }
        writer.write_all(&buffer[..read])?;
        total += u64::try_from(read).unwrap_or(u64::MAX);
    }
}

fn hash_file(file: &mut File, stop: &AtomicBool) -> Result<String> {
    let mut hash = Sha256::new(&SHA256);
    let mut buffer = vec![0_u8; BUFFER_BYTES];
    loop {
        cancelled(stop)?;
        let read = file.read(&mut buffer).context("read the zip")?;
        if read == 0 {
            return Ok(hex(hash.finish().as_ref()));
        }
        hash.update(&buffer[..read]);
    }
}

const UPLOAD_LIMIT_ENV: &str = "VELNOR_ARTIFACT_UPLOAD_LIMIT";
const FILES_LIMIT_ENV: &str = "VELNOR_ARTIFACT_FILES_LIMIT";

fn limit_of(variable: &str, default: u64) -> u64 {
    if cfg!(feature = "test-support") {
        std::env::var(variable)
            .ok()
            .and_then(|text| text.parse::<u64>().ok())
            .unwrap_or(default)
    } else {
        default
    }
}

struct Capped {
    file: File,
    position: u64,
    size: u64,
    limit: u64,
    exceeded: Arc<AtomicBool>,
}

impl Write for Capped {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let written = self.file.write(buffer)?;
        self.position += u64::try_from(written).unwrap_or(u64::MAX);
        self.size = self.size.max(self.position);
        if self.size > self.limit {
            self.exceeded.store(true, Ordering::Relaxed);
            return Err(std::io::Error::other(
                "the archive is over the upload limit",
            ));
        }
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

impl Seek for Capped {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.position = self.file.seek(to)?;
        Ok(self.position)
    }
}

#[cfg(feature = "test-support")]
fn hold_prepare_gate(stop: &AtomicBool) -> Result<()> {
    let Some(gate) = std::env::var_os("VELNOR_TEST_ARTIFACT_PREPARE_GATE") else {
        return Ok(());
    };
    let gate = PathBuf::from(gate);
    let mut reached = gate.clone().into_os_string();
    reached.push(".reached");
    std::fs::write(&reached, b"").context("mark the prepare gate")?;
    drop(std::fs::File::open(&gate).context("open the prepare gate")?);
    cancelled(stop)
}

pub(super) fn prepare(
    files: &[(PathBuf, String)],
    roots: &JobRoots,
    stop: &AtomicBool,
) -> Result<(u64, TempZip, File)> {
    cancelled(stop)?;
    #[cfg(feature = "test-support")]
    hold_prepare_gate(stop)?;
    let files_limit = announced(files, roots, stop)?;
    cancelled(stop)?;
    let temp = TempZip::new(roots)?;
    let file = temp.file()?;
    Ok((files_limit, temp, file))
}

fn announced(files: &[(PathBuf, String)], roots: &JobRoots, stop: &AtomicBool) -> Result<u64> {
    if files.len() > MAX_MEMBERS {
        bail!(
            "artifact has {} files, exceeding the {MAX_MEMBERS}-file limit; split it into artifacts with fewer files",
            files.len()
        );
    }
    let mut announced = 0_u64;
    for (source, _) in files {
        cancelled(stop)?;
        let opened = roots
            .file(source)
            .with_context(|| format!("open {}", source.display()))?;
        let metadata = opened
            .metadata()
            .with_context(|| format!("stat {}", source.display()))?;
        announced = announced.saturating_add(metadata.len());
    }
    let files_limit = limit_of(FILES_LIMIT_ENV, MAX_EXTRACTED_BYTES);
    if announced > files_limit {
        bail!(
            "artifact holds more than {files_limit} bytes of files, which download-artifact refuses to extract; split it into artifacts of at most that size"
        );
    }
    Ok(files_limit)
}

pub(super) fn write(
    file: File,
    files: &[(PathBuf, String)],
    roots: &JobRoots,
    files_limit: u64,
    stop: &AtomicBool,
) -> Result<Written> {
    let limit = limit_of(UPLOAD_LIMIT_ENV, MAX_UPLOAD_BYTES);
    let exceeded = Arc::new(AtomicBool::new(false));
    let output = Capped {
        file,
        position: 0,
        size: 0,
        limit,
        exceeded: Arc::clone(&exceeded),
    };
    let written = build(output, files, roots, files_limit, stop);
    if exceeded.load(Ordering::Relaxed) {
        bail!(
            "artifact is larger than the {limit}-byte upload limit; split it into smaller uploads"
        );
    }
    written
}

fn build(
    output: Capped,
    files: &[(PathBuf, String)],
    roots: &JobRoots,
    files_limit: u64,
    stop: &AtomicBool,
) -> Result<Written> {
    let mut zip = ZipWriter::new(output);
    let mut remaining = files_limit;
    for (source, entry) in files {
        let mut input = roots
            .file(source)
            .with_context(|| format!("open {}", source.display()))?;
        let metadata = input
            .metadata()
            .with_context(|| format!("stat {}", source.display()))?;
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(COMPRESSION_LEVEL))
            .unix_permissions(metadata.permissions().mode() & 0o777)
            .last_modified_time(
                metadata
                    .modified()
                    .map_or_else(|_| DateTime::default(), dos_time),
            )
            .large_file(remaining.saturating_add(1) >= u64::from(u32::MAX));
        zip.start_file(entry, options)
            .with_context(|| format!("add {entry} to the zip"))?;
        let copied = copy(
            &mut (&mut input).take(remaining.saturating_add(1)),
            &mut zip,
            stop,
        )
        .with_context(|| format!("read {}", source.display()))?;
        if copied > remaining {
            bail!(
                "a file grew while it was being archived and the artifact now holds more than {files_limit} bytes of files, which download-artifact refuses to extract; archive the files once they stop changing"
            );
        }
        remaining -= copied;
    }
    let mut output = zip.finish().context("finish the zip")?.file;
    output.flush().context("flush the zip")?;
    let size = output.metadata().context("stat the zip")?.len();
    std::io::Seek::rewind(&mut output).context("rewind the zip")?;
    Ok(Written {
        size,
        sha256: hash_file(&mut output, stop)?,
    })
}
