// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, anyhow};

use crate::protocol::{DecodedJitConfig, OAuthJwtCredentials};

fn credential<'a>(config: &'a DecodedJitConfig, name: &str) -> Option<&'a str> {
    config
        .credentials
        .data
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
        .filter(|value| !value.is_empty())
}

pub(super) fn oauth_credentials(config: &DecodedJitConfig) -> anyhow::Result<OAuthJwtCredentials> {
    if !config.credentials.scheme.eq_ignore_ascii_case("OAuth") {
        return Err(anyhow!(
            "unsupported JIT credential scheme {}",
            config.credentials.scheme
        ));
    }
    let authorization_url = credential(config, "authorizationUrl")
        .context("JIT credentials have no authorizationUrl")?;
    Ok(OAuthJwtCredentials {
        client_id: credential(config, "clientId")
            .context("JIT credentials have no clientId")?
            .to_owned(),
        authorization_url: authorization_url.to_owned(),
        token_url: credential(config, "oauthEndpointUrl")
            .unwrap_or(authorization_url)
            .to_owned(),
        private_key_pem: config.private_key_pem.clone(),
    })
}
