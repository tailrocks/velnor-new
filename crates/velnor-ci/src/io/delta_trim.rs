// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::CiError;
use crate::github::Repo;

pub(super) fn run(run_id: Option<u64>, pull: Option<u64>) -> Result<String, CiError> {
    let repo =
        std::env::var("GITHUB_REPOSITORY").map_err(|_| CiError::new("set GITHUB_REPOSITORY"))?;
    let github = super::http::HttpGitHub::new(
        super::api_url(),
        super::token()?,
        super::http::DEFAULT_TIMEOUT,
    );
    let repo = Repo::parse(&repo)?;
    match run_id {
        Some(id) => crate::delta_trim::trim_deltas(&github, &repo, id),
        None => crate::delta_sweep::sweep_deltas(&github, &repo, pull),
    }
}
