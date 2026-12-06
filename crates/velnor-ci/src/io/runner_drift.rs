// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::ExitCode;
use std::time::Duration;

use velnor_model::RUNNER_PROTOCOL_VERSION;

use super::{api_url, http, token};
use crate::cli_args::RunnerDriftArgs;
use crate::error::CiError;
use crate::github::Repo;
use crate::runner_drift::{Drift, UNKNOWN_EXIT, compare, latest_tag};
use crate::runner_drift_bug::{Filed, file_bug};

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(15);

fn github() -> Result<http::HttpGitHub, CiError> {
    Ok(http::HttpGitHub::new(api_url(), token()?, LOOKUP_TIMEOUT))
}

fn drift(args: &RunnerDriftArgs) -> Result<Drift, CiError> {
    let latest = match &args.latest {
        Some(tag) => tag.clone(),
        None => latest_tag(&github()?)?,
    };
    compare(RUNNER_PROTOCOL_VERSION, &latest)
}

fn report(args: &RunnerDriftArgs) -> Result<(Drift, Option<Filed>), CiError> {
    let found = drift(args)?;
    if !args.file_bug {
        return Ok((found, None));
    }
    let repo = std::env::var("GITHUB_REPOSITORY")
        .map_err(|_| CiError::new("set GITHUB_REPOSITORY to owner/name"))?;
    let filed = file_bug(&github()?, &Repo::parse(&repo)?, &found)?;
    Ok((found, Some(filed)))
}

pub(super) fn run(args: &RunnerDriftArgs) -> ExitCode {
    match report(args) {
        Ok((found, filed)) => {
            println!("{}", found.line());
            match filed {
                None => ExitCode::from(u8::from(found.behind())),
                Some(Filed::Nothing) => ExitCode::SUCCESS,
                Some(Filed::Opened(number)) => {
                    println!("opened #{number}");
                    ExitCode::SUCCESS
                }
                Some(Filed::Updated(number)) => {
                    println!("updated #{number}");
                    ExitCode::SUCCESS
                }
            }
        }
        Err(error) => {
            eprintln!("velnor-ci runner-drift: {error}");
            ExitCode::from(UNKNOWN_EXIT)
        }
    }
}
