// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use crate::cli::DispatchArgs;
use crate::error::CiError;
use crate::homebrew_dispatch::{Origin, dispatch};
use crate::io::{api_url, http, token};

const SERVER_VARIABLE: &str = "GITHUB_SERVER_URL";
const DEFAULT_SERVER: &str = "https://github.com";
const DISPATCH_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) fn run_dispatch(args: &DispatchArgs) -> Result<String, CiError> {
    let token = token()?;
    if token.is_empty() {
        return Err(CiError::new("set GITHUB_TOKEN to a GitHub token"));
    }
    let api = api_url();
    if !http::trusted_api(&api) {
        return Err(CiError::new(
            "GITHUB_API_URL must use HTTPS or loopback HTTP",
        ));
    }
    let server = std::env::var(SERVER_VARIABLE)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_SERVER.to_owned());
    let server = Origin::parse_https(&server)?;
    let github = http::HttpGitHub::for_workflow_dispatch(api, token.clone(), DISPATCH_TIMEOUT);
    dispatch(
        &github,
        &server,
        &token,
        &args.tap,
        &args.formula,
        &args.tag,
    )
}
