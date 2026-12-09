// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use ring::digest::{self, Context};

use crate::expr::hex_digest;

const DOMAIN: &[u8] = b"velnor-tools-v2";
const KEY_CHARACTERS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolsKey(String);

fn field(context: &mut Context, bytes: &[u8]) {
    let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    context.update(&length.to_be_bytes());
    context.update(bytes);
}

fn optional_field(context: &mut Context, bytes: Option<&[u8]>) {
    match bytes {
        None => context.update(&[0]),
        Some(bytes) => {
            context.update(&[1]);
            field(context, bytes);
        }
    }
}

impl ToolsKey {
    pub(crate) fn of(
        platform: &str,
        mise_version: &str,
        mise_lock: Option<&[u8]>,
        rust_toolchain: Option<&[u8]>,
    ) -> Self {
        let mut context = Context::new(&digest::SHA256);
        field(&mut context, DOMAIN);
        field(&mut context, platform.as_bytes());
        field(&mut context, mise_version.as_bytes());
        optional_field(&mut context, mise_lock);
        optional_field(&mut context, rust_toolchain);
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
