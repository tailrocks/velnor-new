// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use clap::Args;

use crate::handoff::{Expectation, JobKey, PublicKeyBytes};

#[derive(Debug, Args)]
pub struct SourcesKeygenArgs {
    #[arg(
        long,
        value_name = "DIR",
        help = "Directory that receives public.key, which the step then uploads as velnor-key-<job id>[-<matrix key>]-<run_attempt>"
    )]
    pub into: PathBuf,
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
        required = true,
        value_name = "JOB-KEY=TIMEOUT-MINUTES",
        value_parser = Expectation::parse,
        help = "A job that must receive a copy and its timeout-minutes; repeat for each selected job"
    )]
    pub expect: Vec<Expectation>,
    #[arg(
        long,
        help = "owner/name,tag,asset,sha256,dest of one fetched release asset to bundle, as velnor-ci fetch-assets takes it; repeat for each asset"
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
        required = true,
        value_name = "JOB-KEY=TIMEOUT-MINUTES",
        value_parser = Expectation::parse,
        help = "A job that seal will wait for and its timeout-minutes; repeat for each selected job"
    )]
    pub expect: Vec<Expectation>,
}
