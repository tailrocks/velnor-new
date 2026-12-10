// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::{Exchange, SessionRequest, Transport, TransportFail};

use super::visibility_over;
use crate::error::HostError;
use velnor_runner_github::workflow_run::RepositoryVisibility;

struct Reply(Option<(u16, &'static str)>);

impl Transport for Reply {
    fn exchange(&mut self, _request: &SessionRequest) -> Result<Exchange, TransportFail> {
        self.0
            .take()
            .map(|(status, body)| Exchange {
                status,
                body: body.as_bytes().to_vec(),
            })
            .ok_or(TransportFail::Reset)
    }
}

fn lookup(status: u16, body: &'static str) -> Result<RepositoryVisibility, HostError> {
    visibility_over(&mut Reply(Some((status, body))), "pat", 42, "owner/repo")
}

const PRIVATE: &str =
    r#"{"id":42,"name":"repo","full_name":"owner/repo","owner":{"login":"owner"},"private":true}"#;
const PUBLIC: &str =
    r#"{"id":42,"name":"repo","full_name":"owner/repo","owner":{"login":"owner"},"private":false}"#;
const UNSTATED: &str =
    r#"{"id":42,"name":"repo","full_name":"owner/repo","owner":{"login":"owner"}}"#;

#[test]
fn a_private_repository_is_looked_up_as_private() {
    assert_eq!(lookup(200, PRIVATE), Ok(RepositoryVisibility::Private));
}

#[test]
fn a_public_repository_is_looked_up_as_public() {
    assert_eq!(lookup(200, PUBLIC), Ok(RepositoryVisibility::Public));
}

#[test]
fn a_response_without_the_private_flag_is_looked_up_as_public() {
    assert_eq!(lookup(200, UNSTATED), Ok(RepositoryVisibility::Public));
}

#[test]
fn another_repository_id_or_name_is_an_identity_failure() {
    let other_id = r#"{"id":43,"name":"repo","full_name":"owner/repo","owner":{"login":"owner"},"private":false}"#;
    let other_name = r#"{"id":42,"name":"other","full_name":"owner/other","owner":{"login":"owner"},"private":false}"#;
    assert_eq!(lookup(200, other_id), Err(HostError::Identity));
    assert_eq!(lookup(200, other_name), Err(HostError::Identity));
    assert_eq!(
        visibility_over(&mut Reply(None), "pat", 42, "no-slash"),
        Err(HostError::Identity)
    );
}

#[test]
fn http_and_transport_failures_are_endpoint_failures() {
    for status in [401, 404, 500] {
        assert_eq!(lookup(status, "{}"), Err(HostError::Endpoint), "{status}");
    }
    assert_eq!(
        visibility_over(&mut Reply(None), "pat", 42, "owner/repo"),
        Err(HostError::Endpoint)
    );
}
