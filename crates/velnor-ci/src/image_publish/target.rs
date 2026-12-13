// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use super::location::PACKAGE;
use crate::error::CiError;

const IMAGE_FORMAT: &str = "Image must be ghcr.io/<namespace>/<name>, docker.io/<namespace>/<name> or index.docker.io/<namespace>/<name>.";
const TAG_FORMAT: &str =
    "Tag must be 1 to 128 letters, digits, '.', '_' or '-', and must not start with '.' or '-'.";
const MAX_SEGMENT: usize = 128;
const MAX_TAG: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    Ghcr,
    DockerHub,
}

impl Host {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ghcr => "ghcr.io",
            Self::DockerHub => "docker.io",
        }
    }

    #[must_use]
    pub const fn registry(self) -> &'static str {
        match self {
            Self::Ghcr => "ghcr.io",
            Self::DockerHub => "registry-1.docker.io",
        }
    }

    #[must_use]
    pub const fn token_host(self) -> &'static str {
        match self {
            Self::Ghcr => "ghcr.io",
            Self::DockerHub => "auth.docker.io",
        }
    }

    #[must_use]
    pub const fn service(self) -> &'static str {
        match self {
            Self::Ghcr => "ghcr.io",
            Self::DockerHub => "registry.docker.io",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository(String);

impl Repository {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn segment(text: &str) -> bool {
    let edge = |byte: Option<&u8>| byte.is_some_and(u8::is_ascii_alphanumeric);
    let bytes = text.as_bytes();
    text.len() <= MAX_SEGMENT
        && edge(bytes.first())
        && edge(bytes.last())
        && !text.contains("..")
        && bytes
            .iter()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-'))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: Host,
    pub repository: Repository,
}

impl Target {
    pub fn parse(text: &str) -> Result<Self, CiError> {
        let (host, path) = text
            .strip_prefix("ghcr.io/")
            .map(|path| (Host::Ghcr, path))
            .or_else(|| {
                text.strip_prefix("index.docker.io/")
                    .or_else(|| text.strip_prefix("docker.io/"))
                    .map(|path| (Host::DockerHub, path))
            })
            .ok_or_else(|| CiError::new(IMAGE_FORMAT))?;
        match path.split_once('/') {
            Some((namespace, name)) if segment(namespace) && segment(name) => Ok(Self {
                host,
                repository: Repository(path.to_owned()),
            }),
            _ => Err(CiError::new(IMAGE_FORMAT)),
        }
    }

    #[must_use]
    pub fn job_image() -> Self {
        Self {
            host: Host::Ghcr,
            repository: Repository(PACKAGE.to_owned()),
        }
    }
}

impl fmt::Display for Target {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}/{}",
            self.host.name(),
            self.repository.as_str()
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag(String);

impl Tag {
    pub fn parse(text: &str) -> Result<Self, CiError> {
        let valid = (1..=MAX_TAG).contains(&text.len())
            && !text.starts_with(['.', '-'])
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
        if valid {
            Ok(Self(text.to_owned()))
        } else {
            Err(CiError::new(TAG_FORMAT))
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
