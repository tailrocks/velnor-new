// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Read;
use std::time::Duration;

use ureq::RequestBuilder;
use ureq::http::{Response, StatusCode};

use crate::error::CiError;
use crate::github::{GitHub, GitHubGraphql, GitHubWrite};
use crate::release_family::GitHubPost;

mod graphql_url;
mod strict;

pub(super) use strict::{StrictGitHub, same_origin, trusted_api};

pub(super) const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);
const BODY_LIMIT: u64 = 512 * 1024 * 1024;
const ERROR_BODY_LIMIT: u64 = 64 * 1024;
const DETAIL_LIMIT: usize = 500;
const RESPONSE_HEADERS: &[&str] = &["retry-after", "x-ratelimit-remaining", "x-ratelimit-reset"];

pub(super) fn agent(timeout: Duration, no_redirects: bool) -> ureq::Agent {
    let mut config = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false);
    if no_redirects {
        config = config.max_redirects(0).max_redirects_will_error(false);
    }
    config
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(crate::trusted_roots::configured_roots())
                .build(),
        )
        .build()
        .into()
}

/// The anonymous visibility verdict. It connects directly, whatever proxy variables the job
/// sets, and verifies the server only against the `WebPki` roots, so no CA bundle the job
/// environment names can make a server look like GitHub.
pub(super) fn verdict_agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .proxy(None)
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::WebPki)
                .build(),
        )
        .build()
        .into()
}

pub(super) struct HttpGitHub {
    agent: ureq::Agent,
    api: String,
    graphql: String,
    token: String,
    redactions: Vec<String>,
}

impl std::fmt::Debug for HttpGitHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpGitHub")
            .field("api", &self.api)
            .field("graphql", &self.graphql)
            .finish_non_exhaustive()
    }
}

impl HttpGitHub {
    pub(super) fn new(api: String, token: String, timeout: Duration) -> Self {
        Self::with_options(api, token, timeout, true, false)
    }

    fn with_options(
        api: String,
        token: String,
        timeout: Duration,
        follow_redirects: bool,
        bypass_proxy: bool,
    ) -> Self {
        let mut builder = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .root_certs(crate::trusted_roots::configured_roots())
                    .build(),
            );
        if !api.to_ascii_lowercase().starts_with("http://") {
            builder = builder.https_only(true);
        }
        if !follow_redirects {
            builder = builder.max_redirects(0).max_redirects_will_error(false);
        }
        if bypass_proxy {
            builder = builder.proxy(None);
        }
        let graphql = graphql_url::graphql_url(&api);
        Self {
            agent: builder.build().into(),
            api,
            graphql,
            token,
            redactions: Vec::new(),
        }
    }

    fn all_secrets(&self) -> Vec<&str> {
        let mut secrets = Vec::with_capacity(1 + self.redactions.len());
        if !self.token.is_empty() {
            secrets.push(self.token.as_str());
        }
        for item in &self.redactions {
            if !item.is_empty() {
                secrets.push(item.as_str());
            }
        }
        secrets
    }

    fn signed<B>(&self, request: RequestBuilder<B>) -> RequestBuilder<B> {
        request
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("User-Agent", "velnor-ci")
    }

    pub(super) fn exchange_with_secrets(
        what: &str,
        accepted: impl FnOnce(StatusCode) -> bool,
        ok_limit: u64,
        secrets: &[&str],
        response: Result<Response<ureq::Body>, ureq::Error>,
    ) -> Result<(u16, Vec<u8>), CiError> {
        let mut response = response.map_err(|e| transport_error(what, &e, secrets))?;
        let status = response.status();
        if accepted(status) {
            let bytes = super::read_limited(response.body_mut().as_reader(), ok_limit)
                .map_err(|e| CiError::new(redact_and_clean(&format!("{what}: {e}"), secrets)))?;
            return Ok((status.as_u16(), bytes));
        }
        Err(status_error(what, &mut response, secrets))
    }
}

fn body(
    what: &str,
    secrets: &[&str],
    response: Result<Response<ureq::Body>, ureq::Error>,
) -> Result<String, CiError> {
    let mut response = response.map_err(|e| transport_error(what, &e, secrets))?;
    if is_failure(response.status()) {
        return Err(status_error(what, &mut response, secrets));
    }
    let bytes = super::read_limited(response.body_mut().as_reader(), BODY_LIMIT)
        .map_err(|e| CiError::new(redact_and_clean(&format!("{what}: {e}"), secrets)))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn transport_error(what: &str, error: &ureq::Error, secrets: &[&str]) -> CiError {
    let message = redact_and_clean(&format!("{what}: {error}"), secrets);
    if matches!(
        error,
        ureq::Error::Io(_)
            | ureq::Error::Timeout(_)
            | ureq::Error::HostNotFound
            | ureq::Error::ConnectionFailed
    ) {
        CiError::transient(message)
    } else {
        CiError::new(message)
    }
}

fn is_failure(status: StatusCode) -> bool {
    status.is_client_error() || status.is_server_error()
}

fn status_error_details(
    response: &mut Response<ureq::Body>,
    secrets: &[&str],
) -> (u16, Vec<String>) {
    let status = response.status().as_u16();
    let mut raw = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(ERROR_BODY_LIMIT)
        .read_to_end(&mut raw)
        .ok();
    let mut details = describe_body(&raw, secrets);
    for name in RESPONSE_HEADERS.iter().copied() {
        if let Some(value) = response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
        {
            details.push(format!("{name}: {}", redact_and_clean(value, secrets)));
        }
    }
    (status, details)
}

fn format_status_suffix(details: &[String]) -> String {
    if details.is_empty() {
        String::new()
    } else {
        format!(" ({})", details.join(", "))
    }
}

fn classify_status_error(status: u16, details: &[String], message: String) -> CiError {
    if matches!(status, 404 | 410) {
        CiError::missing(message)
    } else if status == 429 || status >= 500 || rate_limited(status, details) {
        CiError::transient(message)
    } else {
        CiError::new(message)
    }
}

fn status_error(what: &str, response: &mut Response<ureq::Body>, secrets: &[&str]) -> CiError {
    let (status, details) = status_error_details(response, secrets);
    let suffix = format_status_suffix(&details);
    let message = format!("{what}: http status: {status}{suffix}");
    classify_status_error(status, &details, message)
}

fn rate_limited(status: u16, details: &[String]) -> bool {
    status == 403
        && details.iter().any(|detail| {
            let detail = detail.to_ascii_lowercase();
            detail.contains("rate limit")
                || detail.starts_with("retry-after")
                || detail == "x-ratelimit-remaining: 0"
        })
}

fn describe_body(raw: &[u8], secrets: &[&str]) -> Vec<String> {
    if let Ok(serde_json::Value::Object(fields)) = serde_json::from_slice(raw) {
        let details: Vec<String> = ["message", "documentation_url"]
            .into_iter()
            .filter_map(|key| {
                fields
                    .get(key)
                    .and_then(serde_json::Value::as_str)
                    .map(|text| format!("{key}: {}", redact_and_clean(text, secrets)))
            })
            .collect();
        if !details.is_empty() {
            return details;
        }
    }
    let text = redact_and_clean(&String::from_utf8_lossy(raw), secrets);
    if text.is_empty() {
        Vec::new()
    } else {
        vec![format!("body: {text}")]
    }
}

pub(super) fn redact_and_clean(text: &str, secrets: &[&str]) -> String {
    crate::escape::redact_inert(text, secrets, DETAIL_LIMIT)
}

fn graphql_error_text(parsed: &serde_json::Value, secrets: &[&str]) -> Option<String> {
    parsed
        .get("errors")
        .filter(|errors| !errors.is_null() && errors.as_array().is_none_or(|a| !a.is_empty()))
        .map(|errors| redact_and_clean(&errors.to_string(), secrets))
}

impl GitHub for HttpGitHub {
    fn get(&self, path: &str) -> Result<String, CiError> {
        let url = format!("{}{path}", self.api);
        body(
            &format!("GET {path}"),
            &self.all_secrets(),
            self.signed(self.agent.get(&url)).call(),
        )
    }
}

impl HttpGitHub {
    pub(super) fn get_page(&self, path: &str) -> Result<(String, bool), CiError> {
        let url = format!("{}{path}", self.api);
        let response = self.signed(self.agent.get(&url)).call();
        let next = response.as_ref().is_ok_and(has_next_page);
        body(&format!("GET {path}"), &self.all_secrets(), response).map(|text| (text, next))
    }
}

fn has_next_page(response: &Response<ureq::Body>) -> bool {
    response
        .headers()
        .get_all("link")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| value.contains("rel=\"next\""))
}

impl GitHubPost for HttpGitHub {
    fn post(&self, path: &str, json: &str) -> Result<String, CiError> {
        let url = format!("{}{path}", self.api);
        body(
            &format!("POST {path}"),
            &self.all_secrets(),
            self.signed(self.agent.post(&url))
                .header("Content-Type", "application/json")
                .send(json),
        )
    }
}

impl GitHubGraphql for HttpGitHub {
    fn graphql(&self, query: &str, variables: &str) -> Result<String, CiError> {
        let variables: serde_json::Value = serde_json::from_str(variables)
            .map_err(|e| CiError::new(format!("GraphQL variables are not JSON: {e}")))?;
        let request = serde_json::json!({ "query": query, "variables": variables }).to_string();
        let secrets = self.all_secrets();
        let answer = body(
            "POST graphql",
            &secrets,
            self.signed(self.agent.post(&self.graphql))
                .header("Content-Type", "application/json")
                .send(request),
        )?;
        let parsed: serde_json::Value = serde_json::from_str(&answer)
            .map_err(|e| CiError::new(format!("POST graphql is not readable: {e}")))?;
        match parsed.get("errors").filter(|errors| !errors.is_null()) {
            Some(errors) => Err(CiError::new(format!(
                "POST graphql failed: {}",
                redact_and_clean(&errors.to_string(), &secrets)
            ))),
            None => Ok(answer),
        }
    }
}

impl GitHubWrite for HttpGitHub {
    fn wait(&self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn upload(&self, url: &str, bytes: &[u8]) -> Result<String, CiError> {
        body(
            &format!("POST {url}"),
            &self.all_secrets(),
            self.signed(self.agent.post(url))
                .header("Content-Type", "application/octet-stream")
                .send(bytes),
        )
    }

    fn patch(&self, path: &str, json: &str) -> Result<String, CiError> {
        let url = format!("{}{path}", self.api);
        body(
            &format!("PATCH {path}"),
            &self.all_secrets(),
            self.signed(self.agent.patch(&url))
                .header("Content-Type", "application/json")
                .send(json),
        )
    }

    fn delete(&self, path: &str) -> Result<(), CiError> {
        let url = format!("{}{path}", self.api);
        body(
            &format!("DELETE {path}"),
            &self.all_secrets(),
            self.signed(self.agent.delete(&url)).call(),
        )
        .map(drop)
    }
}

impl HttpGitHub {
    /// Open the content of a release asset. The API answers with a redirect to signed storage,
    /// and the agent drops the `Authorization` header when it follows it.
    pub(super) fn open_asset(&self, path: &str) -> Result<Box<dyn Read + Send>, CiError> {
        self.open_download(path, "application/octet-stream")
    }

    pub(super) fn open_actions_artifact(
        &self,
        path: &str,
    ) -> Result<Box<dyn Read + Send>, CiError> {
        self.open_download(path, "application/vnd.github+json")
    }

    fn open_download(&self, path: &str, accept: &str) -> Result<Box<dyn Read + Send>, CiError> {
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
            .header("Accept", accept)
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("User-Agent", "velnor-ci")
            .call()
            .map_err(|e| transport_error(&what, &e, &secrets))?;
        if !response.status().is_success() {
            return Err(status_error(&what, &mut response, &secrets));
        }
        Ok(Box::new(response.into_body().into_reader()))
    }

    /// The body of a GET of `path`, `None` on any failure or a body over `limit` bytes.
    pub(super) fn get_bytes(&self, path: &str, limit: u64) -> Option<Vec<u8>> {
        let url = format!("{}{path}", self.api);
        let mut response = self.signed(self.agent.get(&url)).call().ok()?;
        if is_failure(response.status()) {
            return None;
        }
        super::read_limited(response.body_mut().as_reader(), limit).ok()
    }
}

#[cfg(test)]
mod tests;
