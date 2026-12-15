// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::paths::SCALE_SET_ENDPOINT;
use crate::refresh::{StatusClass, classify_status};
use crate::{Statistics, WireError};

use super::error::{SessionError, reject};
use super::request::{Exchange, Method, SessionRequest, Transport};
use super::retry::{API_QUERY, execute, fresh_gate, json_content};

pub struct QueueSession {
    pub session_id: String,

    pub message_queue_url: String,
    statistics: Option<Statistics>,
    token: String,
}

impl QueueSession {
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    #[must_use]
    pub fn statistics(&self) -> Option<&Statistics> {
        self.statistics.as_ref()
    }
}

impl fmt::Debug for QueueSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("QueueSession")
            .field("session_id", &self.session_id)
            .field("message_queue_url", &self.message_queue_url)
            .field("statistics", &self.statistics)
            .field("token", &"[redacted]")
            .finish()
    }
}

impl Drop for QueueSession {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

pub fn create_session<T>(
    transport: &mut T,
    scale_set_id: i64,
    owner: &str,
    admin_token: &str,
) -> Result<QueueSession, SessionError>
where
    T: Transport + ?Sized,
{
    if owner.is_empty() || admin_token.is_empty() {
        return Err(SessionError::Wire(WireError::RegistrationRejected));
    }
    let body = serde_json::to_vec(&Owner { owner_name: owner }).map_err(|_| WireError::Encode)?;
    let request = session_request(
        Method::Post,
        format!("{SCALE_SET_ENDPOINT}/{scale_set_id}/sessions"),
        admin_token,
        body,
    );
    let exchange = execute(transport, &request)?;
    finish(&exchange)
}

pub fn refresh_session<T>(
    transport: &mut T,
    scale_set_id: i64,
    session_id: &str,
    admin_token: &str,
) -> Result<QueueSession, SessionError>
where
    T: Transport + ?Sized,
{
    if session_id.is_empty() || admin_token.is_empty() {
        return Err(SessionError::Wire(WireError::RegistrationRejected));
    }
    let request = session_request(
        Method::Patch,
        format!("{SCALE_SET_ENDPOINT}/{scale_set_id}/sessions/{session_id}"),
        admin_token,
        Vec::new(),
    );
    let exchange = execute(transport, &request)?;
    finish(&exchange)
}

pub fn refresh_if_current<T>(
    transport: &mut T,
    scale_set_id: i64,
    held: &QueueSession,
    expired_session_id: &str,
    expired_token: &str,
    admin_token: &str,
) -> Result<Option<QueueSession>, SessionError>
where
    T: Transport + ?Sized,
{
    if held.session_id != expired_session_id || held.token() != expired_token {
        return Ok(None);
    }
    refresh_session(transport, scale_set_id, &held.session_id, admin_token).map(Some)
}

fn session_request(
    method: Method,
    path: String,
    admin_token: &str,
    body: Vec<u8>,
) -> SessionRequest {
    SessionRequest {
        method,
        path,
        query: Some(API_QUERY.to_owned()),
        headers: vec![
            json_content(),
            ("Authorization".to_owned(), format!("Bearer {admin_token}")),
        ],
        body,
    }
}

fn finish(exchange: &Exchange) -> Result<QueueSession, SessionError> {
    if exchange.status >= 500 {
        return Err(SessionError::Uncertain);
    }
    match classify_status(exchange.status, &fresh_gate()) {
        Ok(StatusClass::Ok) => decode(&exchange.body),
        Ok(class) => Err(reject(class)),
        Err(error) => Err(SessionError::Wire(error)),
    }
}

fn decode(body: &[u8]) -> Result<QueueSession, SessionError> {
    let parsed: Body = serde_json::from_slice(body).map_err(|_| WireError::Malformed)?;
    if parsed.session_id.is_empty()
        || parsed.message_queue_url.is_empty()
        || parsed.message_queue_access_token.is_empty()
    {
        return Err(SessionError::Wire(WireError::Malformed));
    }
    Ok(QueueSession {
        session_id: parsed.session_id,
        message_queue_url: parsed.message_queue_url,
        statistics: parsed.statistics,
        token: parsed.message_queue_access_token,
    })
}

#[derive(Serialize)]
struct Owner<'a> {
    #[serde(rename = "ownerName")]
    owner_name: &'a str,
}

#[derive(Deserialize)]
struct Body {
    #[serde(rename = "sessionId")]
    session_id: String,
    #[serde(rename = "messageQueueUrl")]
    message_queue_url: String,
    #[serde(rename = "messageQueueAccessToken")]
    message_queue_access_token: String,
    #[serde(default)]
    statistics: Option<Statistics>,
}
