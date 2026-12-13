// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{api_url, http, read_metrics, required_check, token, write_metrics};
use crate::cli::{CollectArgs, CompareArgs};
use crate::collect::collect;
use crate::compare::{compare, compare_across_populations};
use crate::error::CiError;
use crate::github::Repo;

pub(super) fn run_collect(args: &CollectArgs) -> Result<String, CiError> {
    let token = token()?;
    let repo = Repo::parse(&args.repo)?;
    let github = http::HttpGitHub::new(api_url(), token, http::DEFAULT_TIMEOUT);
    let metrics = collect(
        &github,
        &repo,
        args.run_id,
        args.allow_rerun,
        &required_check(),
    )?;
    if let Some(path) = &args.output {
        write_metrics(path, &metrics)?;
    }
    Ok(metrics.summary())
}

pub(super) fn run_compare(args: &CompareArgs) -> Result<String, CiError> {
    let a = read_metrics(&args.a)?;
    let b = read_metrics(&args.b)?;
    if args.allow_different_populations {
        compare_across_populations(&a, &b)
    } else {
        compare(&a, &b)
    }
}
