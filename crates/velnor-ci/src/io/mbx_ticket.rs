// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use ureq::tls::TlsConfig;

use super::{OUTPUT_VARIABLE, append_to, now_seconds, read_limited};
use crate::cli::{MbxGrantArgs, MbxRedeemArgs};
use crate::escape::escape;
use crate::mbx_ticket::{
    OidcAnswer, REDEEM_PATH, env_lines, parse_credential, redeem_body, refusal_code, ticket_age,
};

const OIDC_URL_VARIABLE: &str = "ACTIONS_ID_TOKEN_REQUEST_URL";
const OIDC_TOKEN_VARIABLE: &str = "ACTIONS_ID_TOKEN_REQUEST_TOKEN";
const TICKET_VARIABLE: &str = "MBX_TICKET";
const ENV_VARIABLE: &str = "GITHUB_ENV";
const GRANT_TIMEOUT: Duration = Duration::from_secs(30);
const REDEEM_TIMEOUT: Duration = Duration::from_secs(20);
const BODY_LIMIT: u64 = 64 * 1024;
const TITLE: &str = "mbx cluster cache";

fn warning(message: &str) -> String {
    format!("::warning title={TITLE}::{}\n", escape(message, false))
}

fn notice(message: &str) -> String {
    format!("::notice title={TITLE}::{}\n", escape(message, false))
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .tls_config(
            TlsConfig::builder()
                .root_certs(crate::trusted_roots::configured_roots())
                .build(),
        )
        .build()
        .into()
}

fn answer(
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<(u16, String), String> {
    let mut response = response.map_err(|error| format!("the request failed: {error}"))?;
    let status = response.status().as_u16();
    let bytes = read_limited(response.body_mut().as_reader(), BODY_LIMIT)
        .map_err(|error| error.to_string())?;
    Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
}

enum Grant {
    Ticket(String),
    NoOidc,
    Failed(String),
}

fn request_ticket(audience: &str) -> Grant {
    let (Some(url), Some(token)) = (
        std::env::var(OIDC_URL_VARIABLE)
            .ok()
            .filter(|url| !url.is_empty()),
        std::env::var(OIDC_TOKEN_VARIABLE)
            .ok()
            .filter(|token| !token.is_empty()),
    ) else {
        return Grant::NoOidc;
    };
    if audience.is_empty()
        || !audience
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
    {
        return Grant::Failed("the audience holds a character that needs escaping".to_owned());
    }
    let separator = if url.contains('?') { '&' } else { '?' };
    let response = agent(GRANT_TIMEOUT)
        .get(format!("{url}{separator}audience={audience}"))
        .header("Authorization", format!("Bearer {token}"))
        .header("Accept", "application/json")
        .header("User-Agent", "velnor-ci")
        .call();
    match answer(response) {
        Ok((200, body)) => match serde_json::from_str::<OidcAnswer>(&body) {
            Ok(oidc)
                if oidc.value.split('.').count() == 3
                    && !oidc.value.contains(char::is_whitespace) =>
            {
                Grant::Ticket(oidc.value)
            }
            _ => Grant::Failed("the OIDC answer holds no token".to_owned()),
        },
        Ok((status, _)) => Grant::Failed(format!("the OIDC endpoint answered {status}")),
        Err(reason) => Grant::Failed(reason),
    }
}

pub(super) fn grant(args: &MbxGrantArgs) -> String {
    let (ticket, report) = match request_ticket(&args.audience) {
        Grant::Ticket(ticket) => (ticket, String::new()),
        Grant::NoOidc => (
            String::new(),
            notice("no OIDC token is available to this run, so no cache ticket is requested"),
        ),
        Grant::Failed(reason) => (
            String::new(),
            warning(&format!("no cache ticket: {reason}")),
        ),
    };
    match append_to(OUTPUT_VARIABLE, &format!("ticket={ticket}\n")) {
        Ok(()) => report,
        Err(error) => report + &warning(&error.to_string()),
    }
}

fn redeem_ticket(url: &str, ticket: &str) -> Result<String, String> {
    let base = url.trim_end_matches('/');
    let response = agent(REDEEM_TIMEOUT)
        .post(format!("{base}{REDEEM_PATH}"))
        .header("Content-Type", "application/json")
        .header("User-Agent", "velnor-ci")
        .send(redeem_body(ticket).as_str());
    let (status, body) = answer(response)?;
    if status != 200 {
        return Err(format!(
            "the cache server refused the ticket ({status} {})",
            refusal_code(&body)
        ));
    }
    let credential = parse_credential(&body)?;
    let masked = format!("::add-mask::{}\n", credential.token);
    append_to(ENV_VARIABLE, &env_lines(base, &credential)).map_err(|error| error.to_string())?;
    Ok(masked + &notice(&format!("the cache is {}", credential.mode.as_str())))
}

pub(super) fn redeem(args: &MbxRedeemArgs) -> String {
    let ticket = std::env::var(TICKET_VARIABLE).unwrap_or_default();
    if ticket.is_empty() {
        return notice("no cache ticket, so the build keeps its local cache");
    }
    let age = ticket_age(&ticket, u64::try_from(now_seconds()).unwrap_or(0))
        .map_or_else(String::new, |age| {
            notice(&format!("the cache ticket is {age} seconds old"))
        });
    match redeem_ticket(&args.url, &ticket) {
        Ok(report) => age + &report,
        Err(reason) => age + &warning(&format!("{reason}; the build keeps its local cache")),
    }
}
