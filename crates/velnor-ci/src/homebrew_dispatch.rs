// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use serde::{Deserialize, Serialize};
use velnor_release::{FormulaName, TapRepo};

use crate::error::CiError;
use crate::escape;
use crate::github::ApiRepo;
use crate::release::PlainName;

const WORKFLOW: &str = "update-formula.yml";
const STATE_LIMIT: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    base: String,
    host: String,
    port: u16,
}

struct ValidatedHttpsUri {
    authority: String,
    host: String,
    port: u16,
    path: String,
}

fn validated_https_port(authority: &str, host: &str, uri_port: Option<u16>) -> Option<u16> {
    let suffix = authority.strip_prefix(host)?;
    if suffix.is_empty() {
        return Some(443);
    }
    let digits = suffix.strip_prefix(':')?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port = digits.parse::<u16>().ok()?;
    (uri_port == Some(port)).then_some(port)
}

fn parse_validated_https_uri(text: &str, err: &str) -> Result<ValidatedHttpsUri, CiError> {
    if text.is_empty()
        || text.chars().any(|c| c.is_whitespace() || c.is_control())
        || text.contains('@')
        || text.contains('?')
        || text.contains('#')
    {
        return Err(CiError::new(err));
    }
    let uri = text
        .parse::<ureq::http::Uri>()
        .map_err(|_| CiError::new(err))?;
    let Some(authority) = uri.authority().filter(|auth| !auth.as_str().contains('@')) else {
        return Err(CiError::new(err));
    };
    let Some(host) = uri.host().filter(|host| !host.is_empty()) else {
        return Err(CiError::new(err));
    };
    if uri.scheme_str() != Some("https") || uri.query().is_some() {
        return Err(CiError::new(err));
    }
    let port = validated_https_port(authority.as_str(), host, uri.port_u16())
        .ok_or_else(|| CiError::new(err))?;
    Ok(ValidatedHttpsUri {
        authority: authority.as_str().to_owned(),
        host: host.to_owned(),
        port,
        path: uri.path().to_owned(),
    })
}

impl Origin {
    pub fn parse_https(text: &str) -> Result<Self, CiError> {
        let parsed = parse_validated_https_uri(
            text,
            "GITHUB_SERVER_URL must be an HTTPS origin without userinfo, query or fragment",
        )?;
        if parsed.path != "/" {
            return Err(CiError::new(
                "GITHUB_SERVER_URL must use HTTPS with an empty or '/' path and no query or fragment",
            ));
        }
        Ok(Self {
            base: format!("https://{}", parsed.authority),
            host: parsed.host,
            port: parsed.port,
        })
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.base
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.base)
    }
}

pub trait DispatchApi {
    fn get_ok(&self, path: &str) -> Result<Vec<u8>, CiError>;
    fn put_empty(&self, path: &str, context: &str) -> Result<(), CiError>;
    fn post_run(&self, path: &str, json: &str) -> Result<Vec<u8>, CiError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchTarget<'a> {
    Formula(&'a FormulaName),
    Cask(&'a FormulaName),
}

#[derive(Serialize)]
struct DispatchInputs<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    formula: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cask: Option<&'a str>,
    tag: &'a str,
}

#[derive(Serialize)]
struct DispatchRequest<'a> {
    #[serde(rename = "ref")]
    git_ref: &'a str,
    inputs: DispatchInputs<'a>,
    return_run_details: bool,
}

#[derive(Deserialize)]
struct ApiWorkflowState {
    state: String,
}

#[derive(Deserialize)]
struct ApiDispatchRun {
    workflow_run_id: u64,
    run_url: String,
    html_url: String,
}

pub fn dispatch(
    github: &dyn DispatchApi,
    server: &Origin,
    token: &str,
    tap: &TapRepo,
    target: DispatchTarget<'_>,
    tag: &PlainName,
) -> Result<String, CiError> {
    if token.is_empty() {
        return Err(CiError::new("set GITHUB_TOKEN to a GitHub token"));
    }
    let default_branch = fetch_default_branch(github, tap)?;
    ensure_workflow_enabled(github, token, tap)?;
    let dispatch_path = format!("/repos/{tap}/actions/workflows/{WORKFLOW}/dispatches");
    let inputs = match target {
        DispatchTarget::Formula(name) => DispatchInputs {
            formula: Some(name.as_str()),
            cask: None,
            tag: tag.as_str(),
        },
        DispatchTarget::Cask(name) => DispatchInputs {
            formula: None,
            cask: Some(name.as_str()),
            tag: tag.as_str(),
        },
    };
    let body = serde_json::to_string(&DispatchRequest {
        git_ref: &default_branch,
        inputs,
        return_run_details: true,
    })
    .map_err(|error| CiError::new(format!("cannot encode dispatch request: {error}")))?;
    let run_bytes = github
        .post_run(&dispatch_path, &body)
        .map_err(|error| map_missing(error, tap))?;
    let run: ApiDispatchRun = serde_json::from_slice(&run_bytes).map_err(|_| {
        CiError::new(format!(
            "POST {dispatch_path} returned malformed dispatch JSON"
        ))
    })?;
    if run.workflow_run_id == 0 || run.run_url.is_empty() {
        return Err(CiError::new(format!(
            "POST {dispatch_path} returned incomplete dispatch details"
        )));
    }
    let target_name = match target {
        DispatchTarget::Formula(name) | DispatchTarget::Cask(name) => name,
    };
    validate_run_html_url(&run.html_url, server, token, tap, run.workflow_run_id)?;
    Ok(format!(
        "dispatched {target_name} {tag} to {tap}: run {} {}\n",
        run.workflow_run_id, run.html_url
    ))
}

fn fetch_default_branch(github: &dyn DispatchApi, tap: &TapRepo) -> Result<String, CiError> {
    let repo_path = format!("/repos/{tap}");
    let bytes = github
        .get_ok(&repo_path)
        .map_err(|error| map_missing(error, tap))?;
    let repo: ApiRepo = serde_json::from_slice(&bytes).map_err(|_| {
        CiError::new(format!(
            "GET {repo_path} returned malformed repository JSON"
        ))
    })?;
    if repo.default_branch.is_empty() {
        return Err(CiError::new(format!(
            "GET {repo_path} returned an empty default_branch"
        )));
    }
    Ok(repo.default_branch)
}

fn ensure_workflow_enabled(
    github: &dyn DispatchApi,
    token: &str,
    tap: &TapRepo,
) -> Result<(), CiError> {
    let workflow_path = format!("/repos/{tap}/actions/workflows/{WORKFLOW}");
    let bytes = github
        .get_ok(&workflow_path)
        .map_err(|error| map_missing(error, tap))?;
    let workflow: ApiWorkflowState = serde_json::from_slice(&bytes).map_err(|_| {
        CiError::new(format!(
            "GET {workflow_path} returned malformed workflow JSON"
        ))
    })?;
    match workflow.state.as_str() {
        "active" => Ok(()),
        "disabled_inactivity" => github
            .put_empty(
                &format!("/repos/{tap}/actions/workflows/{WORKFLOW}/enable"),
                &format!("could not enable {WORKFLOW} in {tap}"),
            )
            .map_err(|error| map_missing(error, tap)),
        _ => {
            let safe_state = escape::redact_inert(&workflow.state, &[token], STATE_LIMIT);
            Err(CiError::new(format!(
                "workflow {WORKFLOW} in {tap} is in state `{safe_state}` and cannot be dispatched"
            )))
        }
    }
}

fn validate_run_html_url(
    html_url: &str,
    server: &Origin,
    token: &str,
    tap: &TapRepo,
    run_id: u64,
) -> Result<(), CiError> {
    if !token.is_empty() && html_url.contains(token) {
        return Err(CiError::new(
            "GitHub returned an unsafe workflow run html_url",
        ));
    }
    let parsed =
        parse_validated_https_uri(html_url, "GitHub returned an unsafe workflow run html_url")?;
    if !parsed.host.eq_ignore_ascii_case(&server.host) || parsed.port != server.port {
        return Err(CiError::new(
            "GitHub returned a workflow run html_url with an unexpected origin",
        ));
    }
    let suffix = format!("/actions/runs/{run_id}");
    let repo = parsed
        .path
        .strip_prefix('/')
        .and_then(|rest| rest.strip_suffix(&suffix));
    if !repo.is_some_and(|repo| repo.eq_ignore_ascii_case(&tap.to_string())) {
        return Err(CiError::new(
            "GitHub returned a workflow run html_url with an unexpected path",
        ));
    }
    Ok(())
}

fn map_missing(error: CiError, tap: &TapRepo) -> CiError {
    if error.is_missing() {
        CiError::missing(format!(
            "the tap {tap}, or its workflow {WORKFLOW}, was not found, or the token cannot see it; check that the dispatch App is installed on the tap"
        ))
    } else {
        error
    }
}

#[cfg(test)]
mod tests {
    use super::Origin;

    #[test]
    fn origin_parse_https_accepts_only_clean_https_origins() {
        for good in [
            "https://github.com",
            "https://github.com/",
            "https://ghe.example.com:8443",
            "https://ghe.example.com:8443/",
            "https://[::1]:8443",
        ] {
            assert!(Origin::parse_https(good).is_ok(), "{good}");
        }
        assert_eq!(
            Origin::parse_https("https://github.com/")
                .unwrap_or_else(|e| unreachable!("{e}"))
                .as_str(),
            "https://github.com"
        );
        let with_user = ["https://", "u", "@github.com"].concat();
        for bad in [
            "",
            "http://github.com",
            "http://127.0.0.1:8080",
            "https://",
            "https://:443",
            with_user.as_str(),
            "https://github.com/path",
            "https://github.com//",
            "https://github.com?x=1",
            "https://github.com#frag",
            "https://github.com ",
            "https://github.com:notaport",
            "https://github.com:99999",
            "https://github.com:+443",
            "https://github.com:0",
            "https://github.com:0443",
            "https://github.com:",
            "https://[::1]:bad",
        ] {
            assert!(Origin::parse_https(bad).is_err(), "{bad}");
        }
    }
}
