// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use super::{BODY_LIMIT, HttpGitHub, graphql_error_text};
use crate::error::CiError;
use crate::github::{GitHub, GitHubWrite};
use crate::homebrew_dispatch::DispatchApi;
use crate::release_family::GitHubPost;

impl HttpGitHub {
    pub(in crate::io) fn strict(api: String, token: String, timeout: Duration) -> Self {
        Self::with_options(api, token, timeout, false, false)
    }

    pub(in crate::io) fn for_workflow_dispatch(
        api: String,
        token: String,
        timeout: Duration,
    ) -> Self {
        let bypass_proxy = api
            .parse::<ureq::http::Uri>()
            .ok()
            .and_then(|uri| {
                uri.scheme_str()
                    .map(|scheme| scheme.eq_ignore_ascii_case("http"))
            })
            .unwrap_or(false);
        Self::with_options(api, token, timeout, false, bypass_proxy)
    }

    pub(in crate::io) fn with_graphql(mut self, graphql: String) -> Self {
        self.graphql = graphql;
        self
    }

    pub(in crate::io) fn with_redactions(mut self, redactions: Vec<String>) -> Self {
        self.redactions = redactions;
        self
    }

    pub(in crate::io) fn strict_call(
        &self,
        what: &str,
        expected_status: u16,
        response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<Vec<u8>, CiError> {
        let secrets = self.all_secrets();
        let (_, bytes) = Self::exchange_with_secrets(
            what,
            |status| status.as_u16() == expected_status,
            BODY_LIMIT,
            &secrets,
            response,
        )?;
        Ok(bytes)
    }

    pub(in crate::io) fn strict_get(&self, path: &str) -> Result<Vec<u8>, CiError> {
        let url = format!("{}{path}", self.api);
        self.strict_call(
            &format!("GET {path}"),
            200,
            self.signed(self.agent.get(&url)).call(),
        )
    }

    pub(in crate::io) fn strict_post(
        &self,
        path: &str,
        json: &str,
        expected_status: u16,
    ) -> Result<Vec<u8>, CiError> {
        let url = format!("{}{path}", self.api);
        self.strict_call(
            &format!("POST {path}"),
            expected_status,
            self.signed(self.agent.post(&url))
                .header("Content-Type", "application/json")
                .send(json),
        )
    }

    pub(in crate::io) fn strict_upload(&self, url: &str, bytes: &[u8]) -> Result<Vec<u8>, CiError> {
        self.strict_call(
            &format!("POST {url}"),
            201,
            self.signed(self.agent.post(url))
                .header("Content-Type", "application/octet-stream")
                .send(bytes),
        )
    }

    pub(in crate::io) fn strict_patch(&self, path: &str, json: &str) -> Result<Vec<u8>, CiError> {
        let url = format!("{}{path}", self.api);
        self.strict_call(
            &format!("PATCH {path}"),
            200,
            self.signed(self.agent.patch(&url))
                .header("Content-Type", "application/json")
                .send(json),
        )
    }

    pub(in crate::io) fn strict_graphql(
        &self,
        query: &str,
        variables: &serde_json::Value,
    ) -> Result<serde_json::Value, CiError> {
        let secrets = self.all_secrets();
        let request = serde_json::json!({ "query": query, "variables": variables }).to_string();
        let bytes = self.strict_call(
            "POST graphql",
            200,
            self.signed(self.agent.post(&self.graphql))
                .header("Content-Type", "application/json")
                .send(request),
        )?;
        let parsed: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|_| CiError::new("POST graphql is not readable"))?;
        if let Some(detail) = graphql_error_text(&parsed, &secrets) {
            return Err(CiError::new(format!("POST graphql failed: {detail}")));
        }
        Ok(parsed)
    }

    pub(in crate::io) fn strict_delete(&self, path: &str) -> Result<(), CiError> {
        let url = format!("{}{path}", self.api);
        self.strict_call(
            &format!("DELETE {path}"),
            204,
            self.signed(self.agent.delete(&url)).call(),
        )
        .map(drop)
    }

    pub(in crate::io) fn strict_raw_get(
        &self,
        what: &str,
        url: &str,
        accept: &str,
        send_auth: bool,
    ) -> Result<ureq::http::Response<ureq::Body>, CiError> {
        let secrets = self.all_secrets();
        let mut request = self
            .agent
            .get(url)
            .header("Accept", accept)
            .header("User-Agent", "velnor-ci");
        if send_auth {
            request = request
                .header("Authorization", format!("Bearer {}", self.token))
                .header("X-GitHub-Api-Version", "2022-11-28");
        }
        request
            .call()
            .map_err(|e| super::transport_error(what, &e, &secrets))
    }

    pub(in crate::io) fn strict_status_error(
        &self,
        what: &str,
        response: &mut ureq::http::Response<ureq::Body>,
    ) -> CiError {
        let secrets = self.all_secrets();
        super::status_error(what, response, &secrets)
    }

    pub(in crate::io) fn strict_read_body(
        &self,
        what: &str,
        response: &mut ureq::http::Response<ureq::Body>,
        limit: u64,
    ) -> Result<Vec<u8>, CiError> {
        let secrets = self.all_secrets();
        super::super::read_limited(response.body_mut().as_reader(), limit)
            .map_err(|e| CiError::new(super::redact_and_clean(&format!("{what}: {e}"), &secrets)))
    }

    pub(in crate::io) fn redact_error(&self, error: CiError) -> CiError {
        let secrets = self.all_secrets();
        let original = error.to_string();
        if !secrets.iter().any(|s| original.contains(s)) {
            return error;
        }
        let mut cleaned = original;
        for secret in secrets {
            cleaned = cleaned.replace(secret, "***");
        }
        if error.is_missing() {
            CiError::missing(cleaned)
        } else if error.is_transient() {
            CiError::transient(cleaned)
        } else {
            CiError::new(cleaned)
        }
    }
}

#[derive(Debug)]
pub(in crate::io) struct StrictGitHub(pub(in crate::io) HttpGitHub);

impl GitHub for StrictGitHub {
    fn get(&self, path: &str) -> Result<String, CiError> {
        let bytes = self.0.strict_get(path)?;
        String::from_utf8(bytes)
            .map_err(|_| CiError::new(format!("GET {path}: response is not UTF-8")))
    }
}

impl GitHubPost for StrictGitHub {
    fn post(&self, path: &str, json: &str) -> Result<String, CiError> {
        let bytes = self.0.strict_post(path, json, 201)?;
        String::from_utf8(bytes)
            .map_err(|_| CiError::new(format!("POST {path}: response is not UTF-8")))
    }
}

impl GitHubWrite for StrictGitHub {
    fn wait(&self, duration: Duration) {
        self.0.wait(duration);
    }

    fn upload(&self, url: &str, bytes: &[u8]) -> Result<String, CiError> {
        let response = self.0.strict_upload(url, bytes)?;
        String::from_utf8(response)
            .map_err(|_| CiError::new(format!("POST {url}: response is not UTF-8")))
    }

    fn patch(&self, path: &str, json: &str) -> Result<String, CiError> {
        let bytes = self.0.strict_patch(path, json)?;
        String::from_utf8(bytes)
            .map_err(|_| CiError::new(format!("PATCH {path}: response is not UTF-8")))
    }

    fn delete(&self, path: &str) -> Result<(), CiError> {
        self.0.strict_delete(path)
    }
}

impl DispatchApi for HttpGitHub {
    fn get_ok(&self, path: &str) -> Result<Vec<u8>, CiError> {
        self.strict_get(path)
    }

    fn put_empty(&self, path: &str, context: &str) -> Result<(), CiError> {
        let url = format!("{}{path}", self.api);
        let secrets = self.all_secrets();
        let response = self.signed(self.agent.put(&url)).send_empty();
        let mut response = response.map_err(|e| super::transport_error(context, &e, &secrets))?;
        if response.status().as_u16() == 204 {
            return Ok(());
        }
        let (status, details) = super::status_error_details(&mut response, &secrets);
        let suffix = super::format_status_suffix(&details);
        let message = format!("{context}: HTTP {status}{suffix}");
        Err(super::classify_status_error(status, &details, message))
    }

    fn post_run(&self, path: &str, json: &str) -> Result<Vec<u8>, CiError> {
        let url = format!("{}{path}", self.api);
        let what = format!("POST {path}");
        let secrets = self.all_secrets();
        let response = self
            .signed(self.agent.post(&url))
            .header("Content-Type", "application/json")
            .send(json);
        let mut response = response.map_err(|e| super::transport_error(&what, &e, &secrets))?;
        let status = response.status().as_u16();
        if status == 200 {
            return super::super::read_limited(response.body_mut().as_reader(), BODY_LIMIT)
                .map_err(|e| {
                    CiError::new(super::redact_and_clean(&format!("{what}: {e}"), &secrets))
                });
        }
        if status == 204 {
            return Err(CiError::new(
                "GitHub returned no run details; the workflow may already have started",
            ));
        }
        Err(super::status_error(&what, &mut response, &secrets))
    }
}

fn validated_port(uri: &ureq::http::Uri) -> Option<u16> {
    let default = match uri.scheme_str() {
        Some("https") => 443,
        Some("http") => 80,
        _ => return None,
    };
    let authority = uri.authority()?.as_str();
    let host = uri.host().filter(|h| !h.is_empty())?;
    let suffix = authority.strip_prefix(host)?;
    if suffix.is_empty() {
        return Some(default);
    }
    let digits = suffix.strip_prefix(':')?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port = digits.parse::<u16>().ok()?;
    (uri.port_u16() == Some(port)).then_some(port)
}

pub(in crate::io) fn trusted_api(api: &str) -> bool {
    if api.is_empty()
        || api
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '@' | '?' | '#'))
    {
        return false;
    }
    let Ok(uri) = api.parse::<ureq::http::Uri>() else {
        return false;
    };
    if uri
        .authority()
        .is_some_and(|auth| auth.as_str().contains('@'))
        || validated_port(&uri).is_none()
    {
        return false;
    }
    match uri.scheme_str() {
        Some("https") => uri.host().is_some(),
        Some("http") => matches!(uri.host(), Some("127.0.0.1" | "localhost")),
        _ => false,
    }
}

pub(in crate::io) fn same_origin(left: &str, right: &str) -> bool {
    if !trusted_api(left) || !trusted_api(right) {
        return false;
    }
    let (Ok(a), Ok(b)) = (
        left.parse::<ureq::http::Uri>(),
        right.parse::<ureq::http::Uri>(),
    ) else {
        return false;
    };
    a.scheme_str() == b.scheme_str()
        && a.host()
            .zip(b.host())
            .is_some_and(|(x, y)| x.eq_ignore_ascii_case(y))
        && validated_port(&a).is_some()
        && validated_port(&a) == validated_port(&b)
}
