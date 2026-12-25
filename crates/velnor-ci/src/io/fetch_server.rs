// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::CiError;

const SERVER_VARIABLE: &str = "VELNOR_SERVER_URL";
const DEFAULT_SERVER: &str = "https://github.com";

pub(super) struct Server {
    pub(super) authority: String,
    pub(super) forms: Vec<String>,
}

impl Server {
    pub(super) fn from_environment() -> Result<Self, CiError> {
        let base = std::env::var(SERVER_VARIABLE).unwrap_or_else(|_| DEFAULT_SERVER.to_owned());
        let authority = base
            .strip_prefix("https://")
            .filter(|authority| plain_authority(authority))
            .ok_or_else(|| {
                CiError::new(format!(
                    "{SERVER_VARIABLE} must be https://<host>[:<port>] (github.server_url)"
                ))
            })?;
        let mut forms = vec![
            format!("https://{authority}/"),
            format!("http://{authority}/"),
        ];
        let host = host_of(authority);
        forms.extend([
            format!("ssh://git@{host}/"),
            format!("ssh://{host}/"),
            format!("git@{host}:"),
        ]);
        Ok(Self {
            authority: authority.to_owned(),
            forms,
        })
    }

    pub(super) fn host(&self) -> &str {
        host_of(&self.authority)
    }
}

fn host_of(authority: &str) -> &str {
    authority.split(':').next().unwrap_or(authority)
}

fn plain_authority(authority: &str) -> bool {
    let (host, port) = authority
        .split_once(':')
        .map_or((authority, None), |(host, port)| (host, Some(port)));
    !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && port.is_none_or(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
}
