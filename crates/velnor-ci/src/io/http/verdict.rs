// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

#[derive(Clone, Copy)]
pub(in crate::io) enum Route {
    Environment,
    Direct,
}

pub(in crate::io) fn verdict_agent(timeout: Duration, route: Route) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .proxy(match route {
            Route::Environment => ureq::Proxy::try_from_env(),
            Route::Direct => None,
        })
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::WebPki)
                .build(),
        )
        .build()
        .into()
}
