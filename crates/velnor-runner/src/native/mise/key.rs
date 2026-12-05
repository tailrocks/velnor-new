// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use ring::digest;

use crate::expr::hex_digest;

const DOMAIN: &[u8] = b"velnor-tools-v1";
const KEY_CHARACTERS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolsKey(String);

impl ToolsKey {
    pub(crate) fn of(
        platform: &str,
        mise_version: &str,
        mise_lock: &[u8],
        rust_toolchain: Option<&[u8]>,
    ) -> Self {
        let mut context = digest::Context::new(&digest::SHA256);
        for part in [
            DOMAIN,
            platform.as_bytes(),
            mise_version.as_bytes(),
            mise_lock,
        ] {
            context.update(part);
            context.update(&[0]);
        }
        match rust_toolchain {
            None => context.update(b"absent"),
            Some(bytes) => {
                context.update(b"present");
                context.update(&[0]);
                context.update(bytes);
            }
        }
        let mut hex = hex_digest(context.finish().as_ref());
        hex.truncate(KEY_CHARACTERS);
        Self(hex)
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests;
