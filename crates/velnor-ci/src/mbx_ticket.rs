// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

pub const REDEEM_PATH: &str = "/v1/credentials";
const CODE_LIMIT: usize = 64;

#[derive(Serialize)]
struct RedeemRequest<'a> {
    ticket: &'a str,
}

#[must_use]
pub fn redeem_body(ticket: &str) -> String {
    serde_json::to_string(&RedeemRequest { ticket }).unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    ReadOnly,
    ReadWrite,
}

impl Mode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read-only",
            Self::ReadWrite => "read-write",
        }
    }
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct Credential {
    pub token: String,
    pub mode: Mode,
    pub namespace: String,
}

#[derive(Deserialize)]
struct Refusal {
    error: String,
}

fn clean(value: &str) -> bool {
    !value.is_empty() && !value.contains(|c: char| c.is_control())
}

pub fn parse_credential(body: &str) -> Result<Credential, String> {
    let credential: Credential = serde_json::from_str(body)
        .map_err(|_| "the server answer is not a credential".to_owned())?;
    if clean(&credential.token) && clean(&credential.namespace) {
        Ok(credential)
    } else {
        Err("the server answer holds an empty or multi-line value".to_owned())
    }
}

#[must_use]
pub fn refusal_code(body: &str) -> String {
    serde_json::from_str::<Refusal>(body)
        .ok()
        .map(|refusal| refusal.error)
        .filter(|code| {
            !code.is_empty()
                && code.len() <= CODE_LIMIT
                && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        })
        .unwrap_or_else(|| "unrecognized".to_owned())
}

#[must_use]
pub fn env_lines(url: &str, credential: &Credential) -> String {
    format!(
        "MBX_REMOTE_URL={url}\nMBX_REMOTE_NAMESPACE={}\nMBX_REMOTE_TOKEN={}\nMBX_REMOTE_MODE={}\n",
        credential.namespace,
        credential.token,
        credential.mode.as_str()
    )
}

#[derive(Deserialize)]
struct Claims {
    iat: u64,
}

#[must_use]
pub fn ticket_age(ticket: &str, now: u64) -> Option<u64> {
    let payload = ticket.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload).ok()?;
    let claims: Claims = serde_json::from_slice(&bytes).ok()?;
    Some(now.saturating_sub(claims.iat))
}

#[derive(Debug, Deserialize)]
pub struct OidcAnswer {
    pub value: String,
}
