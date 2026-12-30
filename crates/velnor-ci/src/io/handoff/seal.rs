// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use ring::signature::Ed25519KeyPair;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::api::{JobEntry, RunApi, started_before_attempt};
use super::bundle::{AssetFile, anonymous_file, build, sha256_file};
use super::upload::Uploader;
use crate::cli::SourcesSealArgs;
use crate::error::CiError;
use crate::handoff::{
    JobKey, JobState, SEALED_FILE, SIGNATURE_FILE, Wait, judge_consumer, poll_delay,
    signing_message,
};
use crate::handoff_crypto::{SealWriter, sign, signing_key};
use crate::handoff_recipients::{Recipient, key_from_steps};
use crate::io::release_assets_files::Entry;

const SIGNING_KEY_VARIABLE: &str = "VELNOR_SOURCES_SIGNING_KEY";

struct Sealer {
    api: RunApi,
    signer: Ed25519KeyPair,
    uploader: Uploader,
    into: PathBuf,
    temp: PathBuf,
    assets: Vec<(String, PathBuf)>,
    queue_wait_minutes: u32,
}

#[derive(Default)]
struct Progress {
    pending: BTreeMap<JobKey, Recipient>,
    sealed: usize,
    failed: Vec<String>,
}

enum Outcome {
    Waiting(JobState),
    CarriedOver,
    Failed(String),
    Ready([u8; 32]),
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
    let recipients = super::recipients(&args.recipients_env, args.asset.len())?;
    let temp = super::runner_temp()?;
    let entries = args
        .asset
        .iter()
        .map(|text| Entry::parse(text))
        .collect::<Result<Vec<_>, _>>()?;
    let assets = resolve_assets(&entries)?;
    fs::create_dir_all(&args.into)
        .map_err(|e| CiError::new(format!("cannot create {}: {e}", args.into.display())))?;
    let sealer = Sealer {
        api: RunApi::from_env()?,
        signer: signing_key(&Zeroizing::new(super::required(SIGNING_KEY_VARIABLE)?))?,
        uploader: Uploader::from_env()?,
        into: args.into.clone(),
        temp,
        assets,
        queue_wait_minutes: args.queue_wait_minutes,
    };
    sealer.wait_and_seal(recipients)
}

fn resolve_assets(entries: &[Entry]) -> Result<Vec<(String, PathBuf)>, CiError> {
    let root = std::env::current_dir()
        .and_then(fs::canonicalize)
        .map_err(|e| CiError::new(format!("cannot read the workspace directory: {e}")))?;
    entries
        .iter()
        .map(|entry| {
            let file = entry.place(&root, false)?.file().to_path_buf();
            entry.expect_digest(&sha256_file(&file)?)?;
            Ok((entry.name().to_owned(), file))
        })
        .collect()
}

fn locate(jobs: &[JobEntry], recipient: &Recipient, attempt_started: Option<i64>) -> Outcome {
    let all: Vec<&JobEntry> = jobs
        .iter()
        .filter(|job| job.name == recipient.job_name)
        .collect();
    let named: Vec<&JobEntry> = all
        .iter()
        .copied()
        .filter(|job| !started_before_attempt(job.started_at, attempt_started))
        .collect();
    if !all.is_empty() && named.is_empty() {
        return Outcome::CarriedOver;
    }
    match named.as_slice() {
        [] => Outcome::Waiting(JobState::Queued),
        [job] => {
            let succeeded = matches!(
                &job.state,
                JobState::Finished { conclusion } if conclusion == "success"
            );
            let steps: Vec<&str> = job.steps.iter().map(String::as_str).collect();
            match key_from_steps(&steps) {
                Err(why) => Outcome::Failed(why),
                Ok(Some(_)) if succeeded => Outcome::CarriedOver,
                Ok(Some(key)) => Outcome::Ready(key),
                Ok(None) => Outcome::Waiting(job.state.clone()),
            }
        }
        several => Outcome::Failed(format!(
            "{} jobs are named {:?}",
            several.len(),
            recipient.job_name
        )),
    }
}

impl Sealer {
    fn wait_and_seal(&self, recipients: Vec<Recipient>) -> Result<String, CiError> {
        let total = recipients.len();
        let mut progress = Progress {
            pending: recipients
                .into_iter()
                .map(|recipient| (recipient.job.clone(), recipient))
                .collect(),
            ..Progress::default()
        };
        let started = Instant::now();
        let attempt_started = if self.api.ctx.attempt > 1 {
            self.api.attempt_started_at().ok().flatten()
        } else {
            None
        };
        for round in 0_u32.. {
            if self
                .settle(&mut progress, started, attempt_started)
                .is_err()
            {
                break;
            }
            if progress.pending.is_empty() {
                break;
            }
            std::thread::sleep(poll_delay(round, super::jitter()));
        }
        if progress.failed.is_empty() {
            Ok(format!(
                "Sealed {} copies for attempt {}\n",
                progress.sealed, self.api.ctx.attempt
            ))
        } else {
            Err(CiError::new(format!(
                "sealed {} of {total} copies; no copy for: {}",
                progress.sealed,
                progress.failed.join("; ")
            )))
        }
    }

    fn settle(
        &self,
        progress: &mut Progress,
        started: Instant,
        attempt_started: Option<i64>,
    ) -> Result<(), CiError> {
        let outcome = self.api.jobs().and_then(|jobs| {
            let lost = self.visit(progress, &jobs, None, started, attempt_started);
            if lost.is_empty() {
                return Ok(());
            }
            let only: BTreeSet<JobKey> = lost.into_iter().map(|(job, _)| job).collect();
            let again = self.api.jobs()?;
            for (job, reason) in self.visit(progress, &again, Some(&only), started, attempt_started)
            {
                if progress.pending.remove(&job).is_some() {
                    progress.failed.push(format!("{job}: {reason}"));
                }
            }
            Ok(())
        });
        if let Err(why) = &outcome {
            for job in std::mem::take(&mut progress.pending).into_keys() {
                progress.failed.push(format!("{job}: {why}"));
            }
        }
        outcome
    }

    fn visit(
        &self,
        progress: &mut Progress,
        jobs: &[JobEntry],
        only: Option<&BTreeSet<JobKey>>,
        started: Instant,
        attempt_started: Option<i64>,
    ) -> Vec<(JobKey, String)> {
        let now = super::now_epoch();
        let waited = i64::try_from(started.elapsed().as_secs()).unwrap_or(i64::MAX);
        let mut lost = Vec::new();
        let waiting: Vec<Recipient> = progress
            .pending
            .values()
            .filter(|recipient| only.is_none_or(|set| set.contains(&recipient.job)))
            .cloned()
            .collect();
        for recipient in waiting {
            let done = match locate(jobs, &recipient, attempt_started) {
                Outcome::Waiting(state) => {
                    if let Wait::Lost(reason) = judge_consumer(
                        &state,
                        recipient.timeout_minutes,
                        waited,
                        now,
                        self.queue_wait_minutes,
                    ) {
                        lost.push((recipient.job.clone(), reason));
                    }
                    continue;
                }
                Outcome::CarriedOver => {
                    progress.pending.remove(&recipient.job);
                    continue;
                }
                Outcome::Failed(why) => Err(why),
                Outcome::Ready(key) => self.seal_one(&recipient, &key).map_err(|e| e.to_string()),
            };
            progress.pending.remove(&recipient.job);
            match done {
                Ok(()) => progress.sealed += 1,
                Err(why) => progress.failed.push(format!("{}: {why}", recipient.job)),
            }
        }
        lost
    }

    fn seal_one(&self, recipient: &Recipient, key: &[u8; 32]) -> Result<(), CiError> {
        let ctx = &self.api.ctx;
        let name = recipient.job.sources_artifact(ctx.attempt);
        let directory = self.into.join(&name);
        fs::create_dir_all(&directory)
            .map_err(|e| CiError::new(format!("cannot create {}: {e}", directory.display())))?;
        let files: Vec<AssetFile<'_>> = recipient
            .assets
            .iter()
            .filter_map(|index| self.assets.get(*index))
            .map(|(name, file)| AssetFile { name, file })
            .collect();
        let stage = super::stage_directory(&self.temp, &recipient.job);
        let bundle = build(&stage, &files, &self.temp)?;
        let digest = Self::write_sealed(&bundle, key, &directory.join(SEALED_FILE))?;
        let message = signing_message(&recipient.job, ctx.run_id, ctx.attempt, &digest);
        super::write_atomically(
            &directory.join(SIGNATURE_FILE),
            &sign(&self.signer, &message),
        )?;
        let mut archive = self.zip_copy(&directory)?;
        self.uploader
            .upload(&name, &mut archive, super::now_epoch())?;
        Ok(())
    }

    fn write_sealed(bundle: &File, public: &[u8; 32], path: &Path) -> Result<[u8; 32], CiError> {
        let partial = path.with_extension(super::unique("partial"));
        let fail = |e: &dyn std::fmt::Display| {
            CiError::new(format!("cannot seal {}: {e}", path.display()))
        };
        let result = (|| {
            let mut source = bundle;
            source.seek(SeekFrom::Start(0)).map_err(|e| fail(&e))?;
            let file = File::create(&partial).map_err(|e| fail(&e))?;
            let hashing = Hashing {
                inner: BufWriter::new(file),
                hasher: Sha256::new(),
            };
            let mut writer = SealWriter::new(hashing, public)?;
            io::copy(&mut source, &mut writer).map_err(|e| fail(&e))?;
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
