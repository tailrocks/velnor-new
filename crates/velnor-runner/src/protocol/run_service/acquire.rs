// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/protocol.rs

use std::future::Future;

use anyhow::{Context, Result};
use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde_json::Value;

use super::super::error::{BrokerErrorCategory, github_api_error_categorized};
use super::super::http::{GithubHttpResponse, github_json_http_response};
use super::{
    Failure, REQUEST_TIMEOUT, RetryDelays, RetryEnd, RunServiceClient, retry_until,
    run_service_error_code,
};
use crate::exec::JobCancel;
use crate::job_message::{AgentJobRequestMessage, wire::NIL_GUID};
use crate::secret::Secret;

const ACTION: &str = "acquire run-service job";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcquireJobSkipReason {
    NotFound,
    AlreadyAcquired,
    Unprocessable,
}

impl AcquireJobSkipReason {
    fn from_body(body: &str) -> Option<Self> {
        match run_service_error_code(body)? {
            404 => Some(Self::NotFound),
            409 => Some(Self::AlreadyAcquired),
            422 => Some(Self::Unprocessable),
            _ => None,
        }
    }

    const fn category(self) -> BrokerErrorCategory {
        match self {
            Self::NotFound => BrokerErrorCategory::Terminal,
            Self::AlreadyAcquired | Self::Unprocessable => BrokerErrorCategory::Conflict,
        }
    }
}

#[derive(Debug)]
pub struct AcquiredJobPayload {
    pub raw: Secret<Value>,
    pub message: AgentJobRequestMessage,
}

#[derive(Debug)]
pub enum AcquireJobOutcome {
    Acquired(Box<AcquiredJobPayload>),
    Skipped {
        status: StatusCode,
        body: Secret<String>,
        reason: AcquireJobSkipReason,
        category: BrokerErrorCategory,
    },
}

#[derive(Debug, thiserror::Error)]
#[error("transient run-service acquire failure after retries: {0:#}")]
pub struct AcquireRetriesExhausted(#[source] anyhow::Error);

#[must_use]
pub fn is_transient_acquire_error(error: &anyhow::Error) -> bool {
    error
        .chain()
        .any(|cause| cause.downcast_ref::<AcquireRetriesExhausted>().is_some())
}

#[derive(Debug, thiserror::Error)]
#[error("acquire stopped by shutdown after a failed attempt: {0:#}")]
pub struct AcquireStopped(#[source] anyhow::Error);

#[must_use]
pub fn is_acquire_stopped(error: &anyhow::Error) -> bool {
    error
        .chain()
        .any(|cause| cause.downcast_ref::<AcquireStopped>().is_some())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AcquireJobRequest<'a> {
    job_message_id: &'a str,
    #[serde(rename = "runnerOS")]
    runner_os: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    billing_owner_id: Option<&'a str>,
}

pub async fn acquire_job<F, Fut>(
    delays: RetryDelays,
    run_service_url: &str,
    job_message_id: &str,
    runner_os: &str,
    billing_owner_id: Option<&str>,
    stop: &JobCancel,
    fresh_token: F,
) -> Result<AcquireJobOutcome>
where
    F: Fn() -> Fut,
    Fut: Future<Output = Result<String>>,
{
    let url = RunServiceClient::job_url(run_service_url, "acquirejob")?;
    let body = serde_json::to_string(&AcquireJobRequest {
        job_message_id,
        runner_os,
        billing_owner_id,
    })
    .context("serialize acquire job request")?;
    retry_until(delays, stop, || async {
        let token = tokio::select! {
            biased;
            () = stop.cancelled() => {
                return Err(Failure::Fatal(
                    AcquireStopped(anyhow::anyhow!("cancelled while signing in before acquire"))
                        .into(),
                ));
            }
            token = fresh_token() => token
                .context("sign in before the acquire")
                .map_err(Failure::Retry)?,
        };
        acquire_once(url.as_str(), &body, &token).await
    })
    .await
    .map_err(|end| match end {
        RetryEnd::Fatal(error) => error,
        RetryEnd::Exhausted(error) => AcquireRetriesExhausted(error).into(),
        RetryEnd::Stopped(error) => AcquireStopped(error).into(),
    })
}

async fn acquire_once(url: &str, body: &str, token: &str) -> Result<AcquireJobOutcome, Failure> {
    let response = github_json_http_response(
        Method::POST,
        url,
        token,
        Some(body.to_owned()),
        REQUEST_TIMEOUT,
    )
    .await
    .map_err(|error| Failure::Retry(error.context("acquire run-service job request")))?;
    let status = response.status;
    if (200..300).contains(&status) {
        return decode_acquired(&response).map_err(|error| {
            Failure::Retry(github_api_error_categorized(
                ACTION,
                status,
                &format!("parse AgentJobRequestMessage response: {error}"),
                BrokerErrorCategory::Transient,
            ))
        });
    }
    if let Some(reason) = AcquireJobSkipReason::from_body(response.body.expose()) {
        return Ok(AcquireJobOutcome::Skipped {
            status: StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            category: reason.category(),
            reason,
            body: response.body,
        });
    }
    let (category, failure): (_, fn(anyhow::Error) -> Failure) = if is_transient_status(status) {
        (BrokerErrorCategory::Transient, Failure::Retry)
    } else {
        (BrokerErrorCategory::Terminal, Failure::Fatal)
    };
    Err(failure(github_api_error_categorized(
        ACTION,
        status,
        response.body.expose(),
        category,
    )))
}

fn is_transient_status(status: u16) -> bool {
    matches!(status, 401 | 408 | 429 | 500..)
}

fn is_json_body(response: &GithubHttpResponse) -> bool {
    let media_type = response
        .headers
        .expose()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(str::trim);
    response.status != 204
        && media_type.is_some_and(|value| value.eq_ignore_ascii_case("application/json"))
}

fn decode_acquired(response: &GithubHttpResponse) -> Result<AcquireJobOutcome, String> {
    if !is_json_body(response) || response.body.expose().trim().is_empty() {
        return Err("response carries no JSON body".to_owned());
    }
    let raw: Value = serde_json::from_str(response.body.expose())
        .map_err(|error| describe_parse_error(&error, None))?;
    if !raw.is_object() {
        return Err("response is not a JSON object".to_owned());
    }
    let mut deserializer = serde_json::Deserializer::from_str(response.body.expose());
    let message: AgentJobRequestMessage = serde_path_to_error::deserialize(&mut deserializer)
        .map_err(|error| describe_parse_error(error.inner(), Some(error.path())))?;
    if message.job_id == NIL_GUID {
        return Err("acquired job has no job id".to_owned());
    }
    if message.steps.is_empty() {
        return Err("acquired job has no steps".to_owned());
    }
    Ok(acquired(Secret::new(raw), message))
}

fn describe_parse_error(
    error: &serde_json::Error,
    path: Option<&serde_path_to_error::Path>,
) -> String {
    let location = format!(
        "{:?} error at line {} column {}",
        error.classify(),
        error.line(),
        error.column()
    );
    match path {
        Some(path) => format!("{location}, path {path}"),
        None => location,
    }
}

fn acquired(raw: Secret<Value>, message: AgentJobRequestMessage) -> AcquireJobOutcome {
    AcquireJobOutcome::Acquired(Box::new(AcquiredJobPayload { raw, message }))
}
