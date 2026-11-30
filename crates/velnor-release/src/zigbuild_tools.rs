// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;

pub const ZIG_TOOL: &str = "zig";
pub const CARGO_ZIGBUILD_TOOL: &str = "aqua:rust-cross/cargo-zigbuild";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct ZigbuildToolsTask(String);

impl ZigbuildToolsTask {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ZigbuildToolsTask {
    type Error = &'static str;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        if name.split(':').all(|part| {
            part.starts_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '_')
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        }) {
            Ok(Self(name))
        } else {
            Err(
                "expected a literal mise task name (letters, digits, underscores, hyphens and colon-separated segments)",
            )
        }
    }
}
