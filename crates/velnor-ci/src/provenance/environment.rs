// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub(super) fn capture(cwd: &Path, managed: bool) -> Option<(String, PathBuf)> {
    if !supported_overrides(managed) {
        return None;
    }
    let mut projection = BTreeMap::new();
    for (key, value) in std::env::vars_os() {
        let key = key.into_string().ok()?;
        if key.starts_with("CARGO_") || key.starts_with("RUST") {
            projection.insert(key, value.into_string().ok()?);
        }
    }
    let home = std::env::var_os("CARGO_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".cargo"))
        })?;
    let home = velnor_rust::resolve(&cwd.join(home)).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(b"velnor-cargo-environment-v1\0");
    for (key, value) in projection {
        super::field(&mut hasher, key.as_bytes());
        super::field(&mut hasher, value.as_bytes());
    }
    Some((super::hex(hasher.finalize().as_slice()), home))
}

fn supported_overrides(managed: bool) -> bool {
    if std::env::var_os("RUSTUP_AUTO_INSTALL").as_deref() != Some(std::ffi::OsStr::new("0")) {
        return false;
    }
    std::env::vars_os().all(|(key, value)| {
        let Some(key) = key.to_str() else {
            return false;
        };
        (managed && matches!(key, "VELNOR_CARGO_CONFIG" | "VELNOR_CARGO_WRAPPER"))
            || supported_override(key, &value)
    })
}

pub(super) fn supported_override(key: &str, value: &std::ffi::OsStr) -> bool {
    if matches!(key, "VELNOR_CARGO_CONFIG" | "VELNOR_CARGO_WRAPPER") {
        return value.is_empty();
    }
    if key.starts_with("CARGO_") {
        if let Some((_, expected)) = velnor_rust::GENERATED_CARGO_ENV
            .iter()
            .find(|(name, _)| *name == key)
        {
            return value == *expected;
        }
        return matches!(
            key,
            "CARGO_HOME" | "CARGO_TARGET_DIR" | "CARGO_CACHE_AUTO_CLEAN_FREQUENCY"
        ) || key.starts_with("CARGO_PROFILE_")
            || key.starts_with("CARGO_TARGET_")
            || matches!(
                key,
                "CARGO_BUILD_RUSTC"
                    | "CARGO_BUILD_RUSTC_WRAPPER"
                    | "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER"
            )
            || matches!(
                key,
                "CARGO_BUILD_TARGET" | "CARGO_ENCODED_RUSTFLAGS" | "CARGO_TERM_QUIET"
            );
    }
    if key == "RUSTUP_AUTO_INSTALL" {
        return value == "0";
    }
    if key.starts_with("RUST") {
        return matches!(
            key,
            "RUSTUP_TOOLCHAIN"
                | "RUSTFLAGS"
                | "RUSTDOCFLAGS"
                | "RUSTC"
                | "RUSTDOC"
                | "RUSTC_WRAPPER"
                | "RUSTC_WORKSPACE_WRAPPER"
                | "RUSTC_BOOTSTRAP"
                | "RUSTUP_HOME"
        ) || key.starts_with("RUSTC_");
    }
    true
}
