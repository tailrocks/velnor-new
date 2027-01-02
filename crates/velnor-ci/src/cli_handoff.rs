// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use clap::Args;

use crate::handoff::{JobKey, PublicKeyBytes};

#[derive(Debug, Args)]
pub struct SourcesKeygenArgs {}

#[derive(Debug, Args)]
pub struct SourcesStageArgs {
    #[arg(
        long,
        value_name = "JOB-KEY",
        value_parser = JobKey::parse,
        help = "The job id plus matrix key of the job whose stage directory is made under $RUNNER_TEMP/velnor-sources"
    )]
    pub job_key: JobKey,
    #[arg(
        long,
        help = "Create an empty stage without copying restored Cargo trees"
    )]
    pub empty: bool,
    #[arg(
        long,
        help = "Build a reduced policy closure (manifests, Cargo.lock, licenses and minimal target stubs) of the checked-out workspace into policy/"
    )]
    pub reduced_policy: bool,
}

#[derive(Debug, Args)]
pub struct SourcesSealArgs {
    #[arg(
        long,
        value_name = "DIR",
        help = "Directory that receives velnor-sources-<job key>-<run_attempt>/sources.sealed and sources.sig for each job"
    )]
    pub into: PathBuf,
    #[arg(
        long,
        value_name = "NAME",
        help = "The environment variable that holds the recipients, a JSON list of {job_key, job_name, timeout_minutes, assets} for the jobs the plan selects"
    )]
    pub recipients_env: String,
    #[arg(
        long,
        value_name = "MINUTES",
        default_value_t = 0,
        value_parser = clap::value_parser!(u32).range(0..=i64::from(crate::handoff_recipients::MAX_TIMEOUT_MINUTES)),
        help = "The minimum minutes a queued recipient is waited for before it is treated as lost; 0 keeps each recipient's timeout-minutes"
    )]
    pub queue_wait_minutes: u32,
    #[arg(
        long,
        help = "owner/name,tag,asset,sha256,dest of one fetched release asset, as velnor-ci fetch-assets takes it; repeat for each asset; a recipient lists the indices of the ones it declares"
    )]
    pub asset: Vec<String>,
}

#[derive(Debug, Args)]
pub struct SourcesOpenArgs {
    #[arg(
        long,
        value_name = "DIR",
        help = "Directory that receives the downloaded sources.sealed and sources.sig"
    )]
    pub from: PathBuf,
    #[arg(
        long,
        value_name = "HEX",
        value_parser = PublicKeyBytes::parse,
        help = "The 64 hexadecimal characters of [private_sources].signing_public_key"
    )]
    pub public_key: PublicKeyBytes,
    #[arg(
        long,
        value_name = "JOB-KEY",
        value_parser = JobKey::parse,
        help = "This job's key: its job id plus its matrix key"
    )]
    pub job_key: JobKey,
    #[arg(
        long,
        help = "owner/name,tag,asset,sha256,dest of one release asset in the bundle, as velnor-ci fetch-assets takes it; repeat for each asset, in the order seal got them"
    )]
    pub asset: Vec<String>,
}

#[derive(Debug, Args)]
pub struct SourcesBudgetArgs {
    #[arg(
        long,
        value_name = "NAME",
        help = "The environment variable that holds the recipients, as seal reads them"
    )]
    pub recipients_env: String,
    #[arg(
        long,
        value_name = "MINUTES",
        default_value_t = 0,
        help = "The --minutes that a later sources hold gets; when the remaining requests do not cover its polls too, this warns and never fails"
    )]
    pub hold_minutes: u32,
    #[arg(
        long,
        value_name = "MINUTES",
        default_value_t = 0,
        value_parser = clap::value_parser!(u32).range(0..=i64::from(crate::handoff_recipients::MAX_TIMEOUT_MINUTES)),
        help = "The minimum minutes a queued recipient is waited for before it is treated as lost; 0 keeps each recipient's timeout-minutes"
    )]
    pub queue_wait_minutes: u32,
}

#[derive(Debug, Args)]
pub struct SourcesHoldArgs {
    #[arg(
        long,
        value_name = "NAME",
        help = "The environment variable that holds the jobs to wait for, in the form seal reads; an empty list ends at once"
    )]
    pub recipients_env: String,
    #[arg(
        long,
        value_name = "MINUTES",
        help = "Wait for at least this many minutes before giving up with a warning and exit code 0"
    )]
    pub minutes: u32,
    #[arg(
        long,
        value_name = "MINUTE",
        default_value_t = 0,
        help = "Go on waiting until this minute of the private-sources job, counted from its started_at, when that is later than --minutes"
    )]
    pub until_job_minute: u32,
    #[arg(
        long,
        value_name = "MINUTES",
        default_value_t = 0,
        value_parser = clap::value_parser!(u32).range(0..=i64::from(crate::handoff_recipients::MAX_TIMEOUT_MINUTES)),
        help = "The minimum minutes a queued recipient was waited for when the hand-off was priced; 0 keeps each recipient's timeout-minutes"
    )]
    pub queue_wait_minutes: u32,
}
