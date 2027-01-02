// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::num::NonZeroU64;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::facts::TrustedFacts;

pub(crate) const MAX_FRAME: usize = 64 * 1024;

#[derive(Debug, thiserror::Error)]
pub(crate) enum FrameError {
    #[error("the frame is empty or larger than 65536 bytes")]
    Size,
    #[error("the frame is not valid JSON for its type")]
    Json(#[source] serde_json::Error),
}

pub(crate) fn encode<T: Serialize>(message: &T) -> Result<Vec<u8>, FrameError> {
    let body = serde_json::to_vec(message).map_err(FrameError::Json)?;
    if body.is_empty() || body.len() > MAX_FRAME {
        return Err(FrameError::Size);
    }
    let length = u32::try_from(body.len()).map_err(|_| FrameError::Size)?;
    let mut frame = Vec::with_capacity(body.len() + 4);
    frame.extend_from_slice(&length.to_be_bytes());
    frame.extend_from_slice(&body);
    Ok(frame)
}

pub(crate) fn decode<T: DeserializeOwned>(body: &[u8]) -> Result<T, FrameError> {
    if body.is_empty() || body.len() > MAX_FRAME {
        return Err(FrameError::Size);
    }
    serde_json::from_slice(body).map_err(FrameError::Json)
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Token(String);

impl Token {
    pub(crate) fn new(token: String) -> Self {
        Self(token)
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Token(..)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Window {
    Last(NonZeroU64),
    All,
}

impl Window {
    pub(crate) const COMMIT: Self = Self::Last(NonZeroU64::MIN);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FailedStep {
    ReadTree,
    CheckoutIndex,
    Other,
}

impl FailedStep {
    pub(crate) fn reads_only_the_commit(self) -> bool {
        matches!(self, Self::ReadTree | Self::CheckoutIndex)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    FetchMirror {
        token: Option<Token>,
        all_refs: bool,
    },
    RepairMirror {
        token: Option<Token>,
        window: Window,
        failed: FailedStep,
        all_refs: bool,
    },
    BeginCache {
        key: String,
        version: String,
    },
    SealCache {
        bytes: u64,
    },
    AbortCache,
    TouchCache {
        scope: String,
        key: String,
        version: String,
    },
    BeginTool {
        digest: String,
        content: String,
    },
    SealTool {
        digest: String,
        bytes: u64,
    },
    AbortTool,
    PublishSeed {
        sha: String,
        sparse: String,
        path: String,
        sparse_patterns: Vec<String>,
        cone: bool,
    },
    PublishToolsIndex {
        tools_key: String,
        store_key: String,
        activation_digest: String,
        mise_version: String,
        bin_dirs: Vec<String>,
        env_exports: Vec<(String, String)>,
        tool_versions: Vec<(String, String)>,
        mbx_cargo_shim_target: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Response {
    Hello(Box<TrustedFacts>),
    Done { notices: Vec<String> },
    Sound,
    Ready,
    Published { scope: String },
    AlreadyExists,
    Denied(Denied),
    Failed { message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Denied {
    ForkPullRequest,
    ReadOnlyEvent,
}

impl std::fmt::Display for Denied {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ForkPullRequest => "fork pull request",
            Self::ReadOnlyEvent => "event without write access",
        })
    }
}
