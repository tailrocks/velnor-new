// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;
use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use x25519_dalek::StaticSecret;

use super::api::{COPY_LIMIT, RunApi};
use super::bundle::{extract, sha256_file, sha256_reader, staged_path};
use super::install::replace_tree;
use crate::cli::SourcesOpenArgs;
use crate::error::CiError;
use crate::handoff::{
    CARGO_TREES, JobKey, KEY_WAIT_MINUTES, PRIVATE_SOURCES_JOB, SEALED_FILE, SIGNATURE_FILE,
    Target, poll_delay, producer_due, producer_ended, signing_message,
};
use crate::handoff_crypto::{OpenReader, verify};
use crate::io::release_assets_files::Entry;

const RERUN_MESSAGE: &str =
    "re-run all jobs: private-sources must run again to seal to this job's new key";
const SIGNATURE_LENGTH: u64 = 64;

/// The sealed copy is two files, so its zip index is a few hundred bytes. The
/// archive is unauthenticated until the signature is checked, so indexing it may
/// read this much and no more.
const MAX_INDEX_BYTES: u64 = 256 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 2;
const EOCD_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
const CENTRAL_FILE_HEADER_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
const ZIP64_LOCATOR_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x06, 0x07];
const EOCD_LENGTH: usize = 22;
const MAX_EOCD_SEARCH: usize = EOCD_LENGTH + u16::MAX as usize;
const ZIP64_LOCATOR_LENGTH: usize = 20;

/// Fails reads once the shared budget is spent, which bounds what
/// `ZipArchive::new` can allocate for a hostile central directory.
struct IndexBudget<'a, R> {
    inner: R,
    left: &'a Cell<u64>,
}

impl<R: Read> Read for IndexBudget<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buf)?;
        let left = self.left.get().checked_sub(read as u64).ok_or_else(|| {
            std::io::Error::other(format!(
                "the zip directory is larger than {MAX_INDEX_BYTES} bytes"
            ))
        })?;
        self.left.set(left);
        Ok(read)
    }
}

impl<R: Seek> Seek for IndexBudget<'_, R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}

struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

pub(super) fn run(args: &SourcesOpenArgs) -> Result<String, CiError> {
    let temp = super::runner_temp()?;
    let secret = super::keygen::load_private(&temp)?;
    let entries = args
        .asset
        .iter()
        .map(|text| Entry::parse(text))
        .collect::<Result<Vec<_>, _>>()?;
    let api = RunApi::from_env()?;
    download_copy(&api, &args.job_key, &args.from, &temp)?;
    let verified = verify_copy(&api, args, &args.from)?;
    let staging = Staging(create_staging(&temp)?);
    extract_copy(verified, &secret, &staging.0, &entries)?;
    install(&staging.0, &entries)?;
    Ok("Opened the sealed private sources\n".to_owned())
}

fn create_staging(temp: &Path) -> Result<PathBuf, CiError> {
    use std::os::unix::fs::DirBuilderExt;
    let path = temp.join(super::unique("velnor-open"));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&path)
        .map_err(|e| CiError::new(format!("cannot create {}: {e}", path.display())))?;
    Ok(path)
}

fn download_copy(api: &RunApi, job: &JobKey, from: &Path, temp: &Path) -> Result<(), CiError> {
    let name = job.sources_artifact(api.ctx.attempt);
    let deadline = Instant::now() + Duration::from_secs(u64::from(KEY_WAIT_MINUTES) * 60);
    for round in 0_u32.. {
        if let Some(found) = find(api, &name)? {
            return fetch_into(api, found, from, temp);
        }
        let ended = if producer_due(round) {
            api.jobs()?
                .iter()
                .find(|job| job.name == PRIVATE_SOURCES_JOB)
                .and_then(|job| producer_ended(&job.state))
        } else {
            None
        };
        if let Some(reason) = ended {
            return match find(api, &name)? {
                Some(found) => fetch_into(api, found, from, temp),
                None => Err(CiError::new(reason)),
            };
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(poll_delay(round, super::jitter()).min(remaining));
    }
    Err(CiError::new(RERUN_MESSAGE))
}

fn find(api: &RunApi, name: &str) -> Result<Option<u64>, CiError> {
    let listing = api.artifacts(Some(name))?;
    let mut live = listing
        .iter()
        .filter(|artifact| artifact.name == name && !artifact.expired);
    match (live.next(), live.next()) {
        (Some(only), None) => Ok(Some(only.id)),
        (None, _) => Ok(None),
        _ => Err(CiError::new(format!(
            "more than one live artifact is named {name}"
        ))),
    }
}

fn fetch_into(api: &RunApi, id: u64, from: &Path, temp: &Path) -> Result<(), CiError> {
    fs::create_dir_all(from)
        .map_err(|e| CiError::new(format!("cannot create {}: {e}", from.display())))?;
    for name in [SEALED_FILE, SIGNATURE_FILE] {
        drop(fs::remove_file(from.join(name)));
    }
    let scratch = temp.join(super::unique(".velnor-copy"));
    let mut archive = api.download(id, &scratch, COPY_LIMIT)?;
    check_archive_directory(&mut archive)?;
    let budget = Cell::new(MAX_INDEX_BYTES);
    let mut zip = zip::ZipArchive::new(IndexBudget {
        inner: archive,
        left: &budget,
    })
    .map_err(|e| CiError::new(format!("the sealed copy is not a zip archive: {e}")))?;
    budget.set(u64::MAX);
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        return Err(CiError::new(format!(
            "the sealed copy zip has {} entries; at most {MAX_ARCHIVE_ENTRIES} are allowed",
            zip.len()
        )));
    }
    for (name, limit) in [
        (SEALED_FILE, COPY_LIMIT),
        (SIGNATURE_FILE, SIGNATURE_LENGTH),
    ] {
        let member = zip
            .by_name(name)
            .map_err(|_| CiError::new(format!("the sealed copy has no {name}")))?;
        let partial = from.join(super::unique(".partial"));
        let copied = File::create(&partial)
            .and_then(|mut file| std::io::copy(&mut member.take(limit + 1), &mut file))
            .map_err(|e| CiError::new(format!("cannot extract {name}: {e}")))?;
        if copied > limit {
            drop(fs::remove_file(&partial));
            return Err(CiError::new(format!("{name} is larger than {limit} bytes")));
        }
        fs::rename(&partial, from.join(name))
            .map_err(|e| CiError::new(format!("cannot place {name}: {e}")))?;
    }
    Ok(())
}

fn check_archive_directory(archive: &mut File) -> Result<(), CiError> {
    let length = archive
        .seek(SeekFrom::End(0))
        .map_err(|e| CiError::new(format!("cannot inspect the sealed copy zip: {e}")))?;
    let tail_length = usize::try_from(length.min((MAX_EOCD_SEARCH + ZIP64_LOCATOR_LENGTH) as u64))
        .map_err(|_| {
            CiError::new("the sealed copy has no valid end-of-central-directory record")
        })?;
    let tail_start = length - tail_length as u64;
    archive
        .seek(SeekFrom::Start(tail_start))
        .map_err(|e| CiError::new(format!("cannot inspect the sealed copy zip: {e}")))?;
    let mut tail = vec![0; tail_length];
    archive
        .read_exact(&mut tail)
        .map_err(|e| CiError::new(format!("cannot inspect the sealed copy zip: {e}")))?;

    if tail.len() < EOCD_LENGTH {
        return Err(CiError::new(
            "the sealed copy has no valid end-of-central-directory record",
        ));
    }
    let search_start = tail.len().saturating_sub(MAX_EOCD_SEARCH);
    let candidates: Vec<usize> = (search_start..=tail.len().saturating_sub(EOCD_LENGTH))
        .filter(|&position| {
            tail.get(position..position + 4) == Some(EOCD_SIGNATURE.as_slice())
                && u16::from_le_bytes([tail[position + 20], tail[position + 21]]) as usize
                    + position
                    + EOCD_LENGTH
                    == tail.len()
        })
        .collect();
    let [eocd] = candidates.as_slice() else {
        return Err(CiError::new(
            "the sealed copy has no unique end-of-central-directory record",
        ));
    };
    let eocd = *eocd;
    if u16::from_le_bytes([tail[eocd + 20], tail[eocd + 21]]) != 0 {
        return Err(CiError::new(
            "the sealed copy zip has a non-empty end-of-central-directory comment",
        ));
    }

    let locator_start = eocd.saturating_sub(ZIP64_LOCATOR_LENGTH);
    if eocd >= ZIP64_LOCATOR_LENGTH
        && tail.get(locator_start..locator_start + 4) == Some(ZIP64_LOCATOR_SIGNATURE.as_slice())
    {
        return Err(CiError::new("the sealed copy zip uses ZIP64"));
    }

    let record = &tail[eocd..eocd + EOCD_LENGTH];
    let disk = u16::from_le_bytes([record[4], record[5]]);
    let start_disk = u16::from_le_bytes([record[6], record[7]]);
    let disk_entries = u16::from_le_bytes([record[8], record[9]]);
    let total_entries = u16::from_le_bytes([record[10], record[11]]);
    let directory_size = u32::from_le_bytes([record[12], record[13], record[14], record[15]]);
    let directory_offset = u32::from_le_bytes([record[16], record[17], record[18], record[19]]);

    if disk_entries == u16::MAX
        || total_entries == u16::MAX
        || directory_size == u32::MAX
        || directory_offset == u32::MAX
    {
        return Err(CiError::new("the sealed copy zip uses ZIP64"));
    }
    if disk != 0 || start_disk != 0 || disk_entries != total_entries {
        return Err(CiError::new("the sealed copy zip is multi-disk"));
    }
    if u64::from(directory_size) > MAX_INDEX_BYTES {
        return Err(CiError::new(format!(
            "the zip directory is larger than {MAX_INDEX_BYTES} bytes"
        )));
    }
    if usize::from(total_entries) > MAX_ARCHIVE_ENTRIES {
        return Err(CiError::new(format!(
            "the sealed copy zip has {total_entries} entries; at most {MAX_ARCHIVE_ENTRIES} are allowed"
        )));
    }
    let directory_end = u64::from(directory_offset) + u64::from(directory_size);
    let eocd_position = tail_start + eocd as u64;
    if directory_end > eocd_position {
        return Err(CiError::new(
            "the sealed copy zip directory extends past the end-of-central-directory record",
        ));
    }
    archive
        .seek(SeekFrom::Start(u64::from(directory_offset)))
        .map_err(|e| CiError::new(format!("cannot inspect the sealed copy zip: {e}")))?;
    let mut directory_signature = [0; 4];
    let minimum_directory_size =
        u32::try_from(CENTRAL_FILE_HEADER_SIGNATURE.len()).map_err(|_| {
            CiError::new("the sealed copy zip directory does not start with a central-file header")
        })?;
    if directory_size < minimum_directory_size
        || archive.read_exact(&mut directory_signature).is_err()
        || directory_signature != CENTRAL_FILE_HEADER_SIGNATURE
    {
        return Err(CiError::new(
            "the sealed copy zip directory does not start with a central-file header",
        ));
    }
    Ok(())
}

fn verify_copy(api: &RunApi, args: &SourcesOpenArgs, from: &Path) -> Result<File, CiError> {
    let signature = fs::read(from.join(SIGNATURE_FILE))
        .map_err(|e| CiError::new(format!("cannot read {SIGNATURE_FILE}: {e}")))?;
    let mut file = File::open(from.join(SEALED_FILE))
        .map_err(|e| CiError::new(format!("cannot read {SEALED_FILE}: {e}")))?;
    let digest = sha256_reader(&file)
        .map_err(|e| CiError::new(format!("cannot read {SEALED_FILE}: {e}")))?;
    let digest = crate::handoff::decode_hex::<32>(&digest)
        .ok_or_else(|| CiError::new("the sealed file has no digest"))?;
    let message = signing_message(&args.job_key, api.ctx.run_id, api.ctx.attempt, &digest);
    verify(&args.public_key.0, &message, &signature)?;
    file.seek(SeekFrom::Start(0))
        .map_err(|e| CiError::new(format!("cannot rewind {SEALED_FILE}: {e}")))?;
    Ok(file)
}

fn extract_copy(
    file: File,
    secret: &StaticSecret,
    staging: &Path,
    entries: &[Entry],
) -> Result<(), CiError> {
    let mut reader = OpenReader::new(BufReader::new(file), secret)?;
    let names: Vec<&str> = entries.iter().map(Entry::name).collect();
    extract(&mut reader, staging, &names)?;
    for (index, entry) in entries.iter().enumerate() {
        let staged = staged_path(staging, &Target::Asset(index), &names);
        if !staged.is_file() {
            return Err(CiError::new(format!(
                "the sealed bundle lacks the declared asset {}",
                entry.name()
            )));
        }
        entry.expect_digest(&sha256_file(&staged)?)?;
    }
    Ok(())
}

fn install(staging: &Path, entries: &[Entry]) -> Result<(), CiError> {
    let names: Vec<&str> = entries.iter().map(Entry::name).collect();
    let root = std::env::current_dir()
        .and_then(fs::canonicalize)
        .map_err(|e| CiError::new(format!("cannot read the workspace directory: {e}")))?;
    let placements = entries
        .iter()
        .map(|entry| entry.place(&root, true))
        .collect::<Result<Vec<_>, _>>()?;
    let files = (0..entries.len())
        .map(|index| {
            let staged = staged_path(staging, &Target::Asset(index), &names);
            File::open(&staged)
                .map_err(|e| CiError::new(format!("cannot read {}: {e}", staged.display())))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let cargo = super::cargo_home()?;
    for tree in CARGO_TREES {
        let staged = staging.join(tree);
        if staged.is_dir() {
            replace_tree(&staged, &cargo.join(tree))?;
        }
    }
    for ((entry, placement), file) in entries.iter().zip(&placements).zip(files) {
        placement.store(file, |actual| entry.expect_digest(actual))?;
    }
    Ok(())
}
