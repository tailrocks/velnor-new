// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use ureq::http::Response;
use ureq::tls::RootCerts;

use super::http::DEFAULT_TIMEOUT;
use super::ranged::{self, Policy};
use crate::error::CiError;
use crate::github::Repo;
use crate::reports::{Listed, ListedPage};

const PAGE_SIZE: usize = 100;
const PAGE_LIMIT: usize = 50;
const LISTING_LIMIT: u64 = 16 << 20;
const ARCHIVE_LIMIT: u64 = 256 << 20;
const SCALE_VARIABLE: &str = "VELNOR_CI_TIMEOUT_DIVISOR";
const REUSE_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const READ_TIMEOUT: Duration = Duration::from_secs(60);
pub(super) const TRANSFER_TIMEOUT: Duration = Duration::from_mins(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Bound {
    pub(super) timeout: Duration,
    pub(super) download_timeout: Duration,
    connect_timeout: Duration,
    read_timeout: Duration,
    pub(super) attempts: u32,
}

impl Bound {
    fn divided(self, divisor: u32) -> Self {
        Self {
            timeout: scaled_duration(self.timeout, divisor),
            download_timeout: scaled_duration(self.download_timeout, divisor),
            connect_timeout: scaled_duration(self.connect_timeout, divisor),
            read_timeout: scaled_duration(self.read_timeout, divisor),
            attempts: self.attempts,
        }
    }

    pub(super) const DEFAULT: Self = Self {
        timeout: DEFAULT_TIMEOUT,
        download_timeout: DEFAULT_TIMEOUT,
        connect_timeout: CONNECT_TIMEOUT,
        read_timeout: READ_TIMEOUT,
        attempts: 3,
    };
    pub(super) const SEALED: Self = Self {
        timeout: DEFAULT_TIMEOUT,
        download_timeout: TRANSFER_TIMEOUT,
        connect_timeout: CONNECT_TIMEOUT,
        read_timeout: READ_TIMEOUT,
        attempts: 3,
    };
    pub(super) const REUSE: Self = Self {
        timeout: REUSE_TIMEOUT,
        download_timeout: REUSE_TIMEOUT,
        connect_timeout: CONNECT_TIMEOUT,
        read_timeout: READ_TIMEOUT,
        attempts: 1,
    };
}

pub(super) fn harness_divisor() -> u32 {
    std::env::var(SCALE_VARIABLE)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1)
        .max(1)
}

pub(super) fn scaled_duration(duration: Duration, divisor: u32) -> Duration {
    (duration / divisor.max(1)).max(Duration::from_millis(1))
}

pub(super) fn harness_scaled(duration: Duration) -> Duration {
    scaled_duration(duration, harness_divisor())
}

#[derive(Clone)]
pub(super) struct ArtifactApi {
    agent: ureq::Agent,
    api: String,
    token: String,
    bound: Bound,
}

impl std::fmt::Debug for ArtifactApi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArtifactApi")
            .field("api", &self.api)
            .field("bound", &self.bound)
            .finish_non_exhaustive()
    }
}

impl ArtifactApi {
    pub(super) fn new(api: String, token: String, bound: Bound) -> Self {
        let bound = bound.divided(harness_divisor());
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(bound.timeout))
            .timeout_connect(Some(bound.connect_timeout))
            .timeout_per_read(Some(bound.read_timeout))
            .build()
            .into();
        Self {
            agent,
            api,
            token,
            bound,
        }
    }

    fn get(&self, path: &str, timeout: Duration) -> Result<Response<ureq::Body>, CiError> {
        let url = format!("{}{path}", self.api);
        let response: Result<Response<ureq::Body>, ureq::Error> = self
            .agent
            .get(&url)
            .config()
            .timeout_global(Some(timeout))
            .build()
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("User-Agent", "velnor-ci")
            .call();
        response.map_err(|e| {
            let message = format!("GET {path}: {e}");
            // A 404 can be a listed artifact that is not readable yet, so it is retried; a 410
            // says the artifact has expired for good.
            if matches!(e, ureq::Error::StatusCode(410)) {
                CiError::missing(message)
            } else {
                CiError::new(message)
            }
        })
    }

    fn fetch(&self, path: &str, limit: u64) -> Result<Vec<u8>, CiError> {
        let mut response = self.get(path, self.bound.timeout)?;
        super::read_limited(response.body_mut().as_reader(), limit)
            .map_err(|e| e.context(&format!("GET {path}")))
    }

    fn fetch_to_file(&self, path: &str, limit: u64, scratch: &Path) -> Result<File, CiError> {
        let file = super::ranged::unlinked(scratch)
            .map_err(|e| CiError::new(format!("GET {path}: {e}")))?;
        let refused = |response: &mut Response<ureq::Body>| refused(response.status().as_u16());
        let request = ranged::Request {
            url: format!("{}{path}", self.api),
            headers: vec![
                ("Authorization", format!("Bearer {}", self.token)),
                ("Accept", "application/vnd.github+json".to_owned()),
                ("X-GitHub-Api-Version", "2022-11-28".to_owned()),
            ],
            what: format!("GET {path}"),
            roots: RootCerts::WebPki,
            refused: &refused,
        };
        let bound = self.bound;
        let mut policy = Policy::new(
            bound.download_timeout,
            bound.connect_timeout,
            bound.attempts,
        );
        policy.stall_window = policy.stall_window.min(bound.read_timeout);
        ranged::download(&request, policy, limit, &file)?;
        Ok(file)
    }

    fn retrying<T>(
        bound: Bound,
        mut attempt_once: impl FnMut() -> Result<T, CiError>,
    ) -> Result<T, CiError> {
        let mut attempt = 1;
        loop {
            match attempt_once() {
                Ok(value) => return Ok(value),
                Err(error) if error.is_missing() || attempt == bound.attempts => {
                    return Err(error.context(&format!("failed after {attempt} attempts")));
                }
                Err(_) => attempt += 1,
            }
        }
    }

    fn fetch_retrying(&self, path: &str, limit: u64) -> Result<Vec<u8>, CiError> {
        Self::retrying(self.bound, || self.fetch(path, limit))
    }

    pub(super) fn list(&self, repo: &Repo, run_id: u64) -> Result<Vec<Listed>, CiError> {
        self.list_named(repo, run_id, None)
    }

    pub(super) fn json(&self, path: &str) -> Result<Vec<u8>, CiError> {
        self.fetch_retrying(path, LISTING_LIMIT)
    }

    pub(super) fn list_named(
        &self,
        repo: &Repo,
        run_id: u64,
        name: Option<&str>,
    ) -> Result<Vec<Listed>, CiError> {
        let filter = name.map_or_default(|name| format!("&name={name}"));
        let mut listed = Vec::new();
        for page in 1..=PAGE_LIMIT {
            let path = format!(
                "/repos/{repo}/actions/runs/{run_id}/artifacts?per_page={PAGE_SIZE}&page={page}{filter}"
            );
            let bytes = self.fetch_retrying(&path, LISTING_LIMIT)?;
            let parsed: ListedPage = serde_json::from_slice(&bytes)
                .map_err(|e| CiError::new(format!("GET {path}: not an artifact listing: {e}")))?;
            let empty = parsed.artifacts.is_empty();
            listed.extend(parsed.artifacts);
            if empty || listed.len() >= parsed.total_count {
                return Ok(listed);
            }
        }
        Err(CiError::new(format!(
            "run {run_id} lists more than {} artifacts",
            PAGE_LIMIT * PAGE_SIZE
        )))
    }

    /// Streams the archive into `scratch`, an unlinked file, so no archive is held in memory.
    pub(super) fn download(&self, repo: &Repo, id: u64, scratch: &Path) -> Result<File, CiError> {
        self.download_limited(repo, id, scratch, ARCHIVE_LIMIT)
    }

    pub(super) fn download_limited(
        &self,
        repo: &Repo,
        id: u64,
        scratch: &Path,
        limit: u64,
    ) -> Result<File, CiError> {
        let path = format!("/repos/{repo}/actions/artifacts/{id}/zip");
        self.fetch_to_file(&path, limit, scratch)
    }
}

fn refused(status: u16) -> CiError {
    let message = format!("http status: {status}");
    if status == 410 {
        CiError::missing(message)
    } else {
        CiError::new(message)
    }
}

#[cfg(test)]
#[path = "artifact_api_tests.rs"]
mod tests;
