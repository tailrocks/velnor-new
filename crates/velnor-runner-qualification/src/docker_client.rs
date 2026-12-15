// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use bollard::{ClientVersion, Docker, errors::Error};

pub const DOCKER_API_VERSION: &ClientVersion = &ClientVersion {
    major_version: 1,
    minor_version: 53,
};

#[must_use]
pub fn docker_api_prefix() -> String {
    format!(
        "/v{}.{}",
        DOCKER_API_VERSION.major_version, DOCKER_API_VERSION.minor_version
    )
}

#[expect(
    clippy::disallowed_methods,
    reason = "the one place a unix-socket client is built, pinned to the Docker API version every supported daemon accepts"
)]
pub fn connect_unix_socket(path: &str, timeout_seconds: u64) -> Result<Docker, Error> {
    Docker::connect_with_unix(path, timeout_seconds, DOCKER_API_VERSION)
}
