// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::io::Read;
use std::time::Duration;

use ureq::http::Response;

use super::super::ranged::{self, Policy};
use super::{HttpGitHub, status_error, transport_error};
use crate::error::CiError;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const ATTEMPTS: u32 = 3;

impl HttpGitHub {
    /// Open the content of a release asset. The API answers with a redirect to signed storage,
    /// and the agent drops the `Authorization` header when it follows it.
    pub(in crate::io) fn open_asset(&self, path: &str) -> Result<Box<dyn Read + Send>, CiError> {
        let url = format!("{}{path}", self.api);
        let what = format!("GET {path}");
        let secrets = self.all_secrets();
        let mut response = self
            .agent
            .get(&url)
            .config()
            .redirect_auth_headers(ureq::config::RedirectAuthHeaders::Never)
            .build()
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Accept", "application/octet-stream")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("User-Agent", "velnor-ci")
            .call()
            .map_err(|e| transport_error(&what, &e, &secrets))?;
        if !response.status().is_success() {
            return Err(status_error(&what, &mut response, &secrets));
        }
        Ok(Box::new(response.into_body().into_reader()))
    }

    pub(in crate::io) fn download(
        &self,
        path: &str,
        accept: &str,
        limit: u64,
        timeout: Duration,
        file: &File,
    ) -> Result<(), CiError> {
        let what = format!("GET {path}");
        let secrets = self.all_secrets();
        let refused = |response: &mut Response<ureq::Body>| status_error(&what, response, &secrets);
        let request = ranged::Request {
            url: format!("{}{path}", self.api),
            headers: vec![
                ("Authorization", format!("Bearer {}", self.token)),
                ("Accept", accept.to_owned()),
                ("X-GitHub-Api-Version", "2022-11-28".to_owned()),
            ],
            what: what.clone(),
            roots: crate::trusted_roots::configured_roots(),
            refused: &refused,
        };
        let policy = Policy::new(timeout, CONNECT_TIMEOUT, ATTEMPTS);
        ranged::download(&request, policy, limit, file).map(drop)
    }
}
