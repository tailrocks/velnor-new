// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use blake3::Hasher;

const STORE_DOMAIN: &[u8] = b"velnor-tools-store-v1";
const ACTIVATION_DOMAIN: &[u8] = b"velnor-mise-activation-v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolsStoreKey(String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActivationDigest(String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolsKey(String);

fn field(hasher: &mut Hasher, bytes: &[u8]) {
    let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    hasher.update(&length.to_be_bytes());
    hasher.update(bytes);
}

fn optional_field(hasher: &mut Hasher, bytes: Option<&[u8]>) {
    match bytes {
        None => {
            hasher.update(&[0]);
        }
        Some(bytes) => {
            hasher.update(&[1]);
            field(hasher, bytes);
        }
    }
}

fn canonical_config(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    let body = normalized.trim_end_matches('\n');
    format!("{body}\n")
}

impl ToolsStoreKey {
    pub(crate) fn of(
        platform: &str,
        mise_version: &str,
        mise_lock: Option<&[u8]>,
        rust_toolchain: Option<&[u8]>,
    ) -> Self {
        let mut hasher = Hasher::new();
        field(&mut hasher, STORE_DOMAIN);
        field(&mut hasher, platform.as_bytes());
        field(&mut hasher, mise_version.as_bytes());
        optional_field(&mut hasher, mise_lock);
        optional_field(&mut hasher, rust_toolchain);
        Self(hasher.finalize().to_hex().to_string())
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl ActivationDigest {
    pub(crate) fn of(accepted_config: &str) -> Self {
        let mut hasher = Hasher::new();
        field(&mut hasher, ACTIVATION_DOMAIN);
        field(&mut hasher, canonical_config(accepted_config).as_bytes());
        Self(hasher.finalize().to_hex().to_string())
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl ToolsKey {
    pub(crate) fn of(store_key: &ToolsStoreKey, activation: &ActivationDigest) -> Self {
        Self(crate::broker::tools_index::derive_tools_key(
            store_key.as_str(),
            activation.as_str(),
        ))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests;
