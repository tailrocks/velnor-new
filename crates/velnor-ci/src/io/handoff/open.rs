// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;
use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use x25519_dalek::StaticSecret;

use super::MAX_ARCHIVE_ENTRIES;
use super::api::{COPY_LIMIT, JobEntry, RunApi, started_before_attempt};
use super::bundle::{extract, sha256_file, sha256_reader, staged_path};
use super::install::replace_tree;
use super::public_archives;
use super::zip_index::{IndexBudget, MAX_INDEX_BYTES, check_archive_directory};
use crate::cli::SourcesOpenArgs;
use crate::error::CiError;
use crate::escape::stderr_line;
use crate::handoff::{
    CARGO_TREES, JobKey, JobState, KEY_WAIT_MINUTES, PRIVATE_SOURCES_JOB, PUBLIC_ARCHIVES,
    REGISTRY_TREES, SEALED_FILE, SIGNATURE_FILE, Target, copy_wait_left, producer_due,
    producer_ended, queued_poll_delay, signing_message,
};
use crate::handoff_crypto::{OpenReader, verify};
use crate::io::artifact_api::harness_scaled;
use crate::io::release_assets_files::Entry;

const RERUN_MESSAGE: &str =
    "re-run all jobs: private-sources must run again to seal to this job's new key";
const CARRIED_OVER: &str = "private-sources did not run in this attempt, its result is from an earlier one, so it cannot seal to this job's new key: use Re-run all jobs";
const SIGNATURE_LENGTH: u64 = 64;
const DISCARDED: &str = ".velnor-discarded-";
const DERIVED_TREES: [&str; 2] = ["registry/src", "git/checkouts"];

struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

pub(super) fn run(args: &SourcesOpenArgs) -> Result<String, CiError> {
    let temp = super::runner_temp()?;
    let secret = super::keygen::consume_private(&temp)?;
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
    let wait = harness_scaled(Duration::from_secs(u64::from(KEY_WAIT_MINUTES) * 60));
    let mut deadline = Instant::now() + wait;
    let mut start_seen = None;
    let mut unlisted = None;
    let began = Instant::now();
    for round in 0_u32.. {
        if let Some(found) = find(api, &name)? {
            return fetch_into(api, found, from, temp);
        }
        let producer = producer_due(round)
            .then(|| started_producer(api))
            .transpose()
            .unwrap_or_else(|why| {
                report_unlisted(&why);
                unlisted = Some(why);
                None
            });
        if let Some(producer) = producer {
            if let Some(reason) = producer_ended(&producer.state, api.ctx.attempt) {
                return match find(api, &name)? {
                    Some(found) => fetch_into(api, found, from, temp),
                    None if carried_over(api, producer.started_at) => {
                        Err(CiError::new(CARRIED_OVER))
                    }
                    None => Err(CiError::new(reason)),
                };
            }
            if let JobState::Running { started_at } = producer.state
                && start_seen.replace(started_at) != Some(started_at)
            {
                let left = harness_scaled(copy_wait_left(started_at, super::now_epoch()));
                deadline = deadline.max(Instant::now() + left);
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(harness_scaled(api.poll_pause(round, began)).min(remaining));
    }
    match find(api, &name)? {
        Some(found) => fetch_into(api, found, from, temp),
        None => Err(unlisted.filter(|_| start_seen.is_none()).map_or_else(
            || CiError::new(RERUN_MESSAGE),
            |why| why.context("cannot list the jobs"),
        )),
    }
}

fn report_unlisted(why: &CiError) {
    eprintln!(
        "{}",
        stderr_line(&format!("cannot list the jobs, trying again: {why}"))
    );
}

fn started_producer(api: &RunApi) -> Result<JobEntry, CiError> {
    let mut waits = false;
    let mut look = 0_u32;
    loop {
        match api.jobs() {
            Ok(jobs) => {
                let started = jobs
                    .into_iter()
                    .find(|job| job.name == PRIVATE_SOURCES_JOB && job.state != JobState::Queued);
                if let Some(producer) = started {
                    return Ok(producer);
                }
                waits = true;
            }
            Err(why) if waits => report_unlisted(&why),
            Err(why) => return Err(why),
        }
        std::thread::sleep(harness_scaled(queued_poll_delay(look, super::jitter())));
        look = look.saturating_add(1);
    }
}

fn carried_over(api: &RunApi, producer_started_at: Option<i64>) -> bool {
    api.ctx.attempt > 1
        && producer_started_at.is_some_and(|producer| {
            started_before_attempt(Some(producer), api.attempt_started_at().ok().flatten())
        })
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
    let budget = Cell::new(MAX_INDEX_BYTES);
    let exceeded = Cell::new(false);
    let mut archive = IndexBudget {
        inner: api.download(id, &scratch, COPY_LIMIT)?,
        left: &budget,
        exceeded: &exceeded,
    };
    check_archive_directory(&mut archive)?;
    let mut zip = zip::ZipArchive::new(archive).map_err(|e| {
        if exceeded.get() {
            CiError::new(format!(
                "the zip index is larger than {MAX_INDEX_BYTES} bytes"
            ))
        } else {
            CiError::new(format!("the sealed copy is not a zip archive: {e}"))
        }
    })?;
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
    let cargo = super::cargo_home()?;
    refuse_links(&cargo)?;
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
    discard_derived(&cargo)?;
    discard_unsigned_archives(staging, &cargo)?;
    for ((entry, placement), file) in entries.iter().zip(&placements).zip(files) {
        placement.store(file, |actual| entry.expect_digest(actual))?;
    }
    for tree in CARGO_TREES {
        let staged = staging.join(tree);
        if staged.is_dir() {
            replace_tree(&staged, &cargo.join(tree), REGISTRY_TREES.contains(&tree))?;
        }
    }
    Ok(())
}

fn discard_unsigned_archives(staging: &Path, cargo: &Path) -> Result<(), CiError> {
    let cache = cargo.join("registry/cache");
    let listed = fs::read_to_string(staging.join(PUBLIC_ARCHIVES)).unwrap_or_default();
    public_archives::discard_unlisted(&cache, &listed).map_err(|e| {
        CiError::new(format!(
            "cannot check the crate archives under {}: {e}",
            cache.display()
        ))
    })
}

fn refuse_links(cargo: &Path) -> Result<(), CiError> {
    for parent in ["registry", "git"] {
        let path = cargo.join(parent);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(CiError::new(format!(
                    "{} is a symbolic link or not a directory",
                    path.display()
                )));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(CiError::new(format!("cannot read {}: {e}", path.display())));
            }
        }
    }
    Ok(())
}

fn discard_derived(cargo: &Path) -> Result<(), CiError> {
    for derived in DERIVED_TREES {
        let path = cargo.join(derived);
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            continue;
        };
        if let Ok(entries) = fs::read_dir(parent) {
            for entry in entries.filter_map(Result::ok) {
                if entry.file_name().to_string_lossy().starts_with(DISCARDED) {
                    remove_any(&entry.path());
                }
            }
        }
        match fs::symlink_metadata(&path) {
            Ok(_) => {
                let aside = parent.join(super::unique(&format!(
                    "{DISCARDED}{}",
                    name.to_string_lossy()
                )));
                fs::rename(&path, &aside).map_err(|e| {
                    CiError::new(format!("cannot move aside {}: {e}", path.display()))
                })?;
                remove_any(&aside);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(CiError::new(format!("cannot read {}: {e}", path.display())));
            }
        }
    }
    Ok(())
}

fn remove_any(path: &Path) {
    drop(fs::remove_dir_all(path));
    drop(fs::remove_file(path));
}
