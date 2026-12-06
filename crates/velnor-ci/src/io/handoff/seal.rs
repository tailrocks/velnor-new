// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use ring::signature::Ed25519KeyPair;
use sha2::{Digest, Sha256};

use super::api::RunApi;
use super::bundle::{AssetFile, anonymous_file};
use super::upload::Uploader;
use crate::cli::SourcesSealArgs;
use crate::error::CiError;
use crate::handoff::{
    Expectation, JobKey, JobState, PUBLIC_KEY_FILE, SEALED_FILE, SIGNATURE_FILE, Wait, decode_hex,
    judge_consumer, poll_delay, signing_message,
};
use crate::handoff_crypto::{SealWriter, sign, signing_key};
use crate::io::release_assets_files::Entry;
use crate::reports::Listed;

const KEY_LIMIT: u64 = 1 << 20;
const SIGNING_KEY_VARIABLE: &str = "VELNOR_SOURCES_SIGNING_KEY";

struct Sealer {
    api: RunApi,
    signer: Ed25519KeyPair,
    uploader: Uploader,
    bundle: File,
    into: PathBuf,
    temp: PathBuf,
}

#[derive(Default)]
struct Progress {
    pending: BTreeMap<JobKey, u32>,
    sealed: usize,
    failed: Vec<String>,
}

struct Hashing<W: Write> {
    inner: W,
    hasher: Sha256,
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(data)?;
        self.hasher.update(&data[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

pub(super) fn run(args: &SourcesSealArgs) -> Result<String, CiError> {
    let mut seen = BTreeMap::new();
    for expectation in &args.expect {
        if seen
            .insert(expectation.job.clone(), expectation.timeout_minutes)
            .is_some()
        {
            return Err(CiError::new(format!(
                "--expect names {} twice",
                expectation.job
            )));
        }
    }
    let temp = super::runner_temp()?;
    let entries = args
        .asset
        .iter()
        .map(|text| Entry::parse(text))
        .collect::<Result<Vec<_>, _>>()?;
    let bundle = build_bundle(&entries, &temp)?;
    fs::create_dir_all(&args.into)
        .map_err(|e| CiError::new(format!("cannot create {}: {e}", args.into.display())))?;
    let sealer = Sealer {
        api: RunApi::from_env()?,
        signer: signing_key(&super::required(SIGNING_KEY_VARIABLE)?)?,
        uploader: Uploader::from_env()?,
        bundle,
        into: args.into.clone(),
        temp,
    };
    sealer.wait_and_seal(&args.expect)
}

fn build_bundle(entries: &[Entry], temp: &Path) -> Result<File, CiError> {
    let root = std::env::current_dir()
        .and_then(fs::canonicalize)
        .map_err(|e| CiError::new(format!("cannot read the workspace directory: {e}")))?;
    let files = entries
        .iter()
        .map(|entry| {
            let placement = entry.place(&root, false)?;
            let file = placement.file().to_path_buf();
            entry.expect_digest(&super::bundle::sha256_file(&file)?)?;
            Ok(file)
        })
        .collect::<Result<Vec<_>, CiError>>()?;
    let assets: Vec<AssetFile<'_>> = entries
        .iter()
        .zip(&files)
        .map(|(entry, file)| AssetFile {
            name: entry.name(),
            file,
        })
        .collect();
    super::bundle::build(&super::cargo_home()?.join("git/db"), &assets, temp)
}

impl Sealer {
    fn wait_and_seal(&self, expect: &[Expectation]) -> Result<String, CiError> {
        let attempt = self.api.ctx.attempt;
        let mut progress = Progress {
            pending: expect
                .iter()
                .map(|e| (e.job.clone(), e.timeout_minutes))
                .collect(),
            ..Progress::default()
        };
        let started = Instant::now();
        for round in 0_u32.. {
            self.collect(&mut progress)?;
            if progress.pending.is_empty() {
                break;
            }
            let lost = self.lost(&progress, started)?;
            if !lost.is_empty() {
                self.collect(&mut progress)?;
                for (job, reason) in lost {
                    if progress.pending.remove(&job).is_some() {
                        progress.failed.push(format!("{job}: {reason}"));
                    }
                }
            }
            if progress.pending.is_empty() {
                break;
            }
            std::thread::sleep(poll_delay(round, super::jitter()));
        }
        if progress.failed.is_empty() {
            Ok(format!(
                "Sealed {} copies for attempt {attempt}\n",
                progress.sealed
            ))
        } else {
            Err(CiError::new(format!(
                "sealed {} of {} copies; no copy for: {}",
                progress.sealed,
                expect.len(),
                progress.failed.join("; ")
            )))
        }
    }

    fn lost(
        &self,
        progress: &Progress,
        started: Instant,
    ) -> Result<Vec<(JobKey, String)>, CiError> {
        let states = self.api.jobs()?;
        let now = super::now_epoch();
        let waited = i64::try_from(started.elapsed().as_secs()).unwrap_or(i64::MAX);
        Ok(progress
            .pending
            .iter()
            .filter_map(|(job, timeout)| {
                let state = states
                    .get(job.as_str())
                    .cloned()
                    .unwrap_or(JobState::Queued);
                match judge_consumer(&state, *timeout, waited, now) {
                    Wait::Lost(reason) => Some((job.clone(), reason)),
                    Wait::Keep => None,
                }
            })
            .collect())
    }

    fn collect(&self, progress: &mut Progress) -> Result<(), CiError> {
        let listing = self.api.artifacts(None)?;
        let attempt = self.api.ctx.attempt;
        let waiting: Vec<JobKey> = progress.pending.keys().cloned().collect();
        for job in waiting {
            let name = job.key_artifact(attempt);
            let live: Vec<&Listed> = listing
                .iter()
                .filter(|artifact| artifact.name == name && !artifact.expired)
                .collect();
            let outcome = match live.as_slice() {
                [] => continue,
                [one] => self.seal_one(&job, one.id),
                several => Err(CiError::new(format!(
                    "{} live artifacts are named {name}",
                    several.len()
                ))),
            };
            progress.pending.remove(&job);
            match outcome {
                Ok(()) => progress.sealed += 1,
                Err(e) => progress.failed.push(format!("{job}: {e}")),
            }
        }
        Ok(())
    }

    fn public_key(&self, job: &JobKey, id: u64) -> Result<[u8; 32], CiError> {
        let scratch = self.temp.join(super::unique(".velnor-key"));
        let archive = self.api.download(id, &scratch, KEY_LIMIT)?;
        let mut zip = zip::ZipArchive::new(archive)
            .map_err(|e| CiError::new(format!("the key of {job} is not a zip archive: {e}")))?;
        let member = zip.by_name(PUBLIC_KEY_FILE).map_err(|_| {
            CiError::new(format!(
                "the key artifact of {job} has no {PUBLIC_KEY_FILE}"
            ))
        })?;
        let mut text = String::new();
        member
            .take(256)
            .read_to_string(&mut text)
            .map_err(|e| CiError::new(format!("cannot read the key of {job}: {e}")))?;
        decode_hex::<32>(&text).ok_or_else(|| {
            CiError::new(format!("the key of {job} is not 64 hexadecimal characters"))
        })
    }

    fn seal_one(&self, job: &JobKey, id: u64) -> Result<(), CiError> {
        let public = self.public_key(job, id)?;
        let ctx = &self.api.ctx;
        let name = job.sources_artifact(ctx.attempt);
        let directory = self.into.join(&name);
        fs::create_dir_all(&directory)
            .map_err(|e| CiError::new(format!("cannot create {}: {e}", directory.display())))?;
        let digest = self.write_sealed(&public, &directory.join(SEALED_FILE))?;
        let message = signing_message(job, ctx.run_id, ctx.attempt, &digest);
        super::write_atomically(
            &directory.join(SIGNATURE_FILE),
            &sign(&self.signer, &message),
        )?;
        let mut archive = self.zip_copy(&directory)?;
        self.uploader
            .upload(&name, &mut archive, super::now_epoch())?;
        Ok(())
    }

    fn write_sealed(&self, public: &[u8; 32], path: &Path) -> Result<[u8; 32], CiError> {
        let partial = path.with_extension(super::unique("partial"));
        let fail = |e: &dyn std::fmt::Display| {
            CiError::new(format!("cannot seal {}: {e}", path.display()))
        };
        let result = (|| {
            let mut bundle = &self.bundle;
            bundle.seek(SeekFrom::Start(0)).map_err(|e| fail(&e))?;
            let file = File::create(&partial).map_err(|e| fail(&e))?;
            let hashing = Hashing {
                inner: BufWriter::new(file),
                hasher: Sha256::new(),
            };
            let mut writer = SealWriter::new(hashing, public)?;
            io::copy(&mut bundle, &mut writer).map_err(|e| fail(&e))?;
            let mut hashing = writer.finish().map_err(|e| fail(&e))?;
            hashing.flush().map_err(|e| fail(&e))?;
            fs::rename(&partial, path).map_err(|e| fail(&e))?;
            Ok(hashing.hasher.finalize().into())
        })();
        if result.is_err() {
            drop(fs::remove_file(&partial));
        }
        result
    }

    fn zip_copy(&self, directory: &Path) -> Result<File, CiError> {
        let fail = |e: &dyn std::fmt::Display| CiError::new(format!("cannot zip the copy: {e}"));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .large_file(true);
        let mut writer = zip::ZipWriter::new(anonymous_file(&self.temp)?);
        for name in [SEALED_FILE, SIGNATURE_FILE] {
            writer.start_file(name, options).map_err(|e| fail(&e))?;
            let mut source = File::open(directory.join(name)).map_err(|e| fail(&e))?;
            io::copy(&mut source, &mut writer).map_err(|e| fail(&e))?;
        }
        writer.finish().map_err(|e| fail(&e))
    }
}
