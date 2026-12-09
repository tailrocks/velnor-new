// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! One table of the config keys `velnor-ci` reads, each with the first release that parses it.
//!
//! A `velnor-ci` older than a key's row fails on the repository's config at run time, so
//! generation refuses the pin when the key is written. A test walks the parsers' own key lists
//! and fails when a key has no row, so a new key cannot land without a gate.
//!
//! The rows live in this crate so that [`HelperGate`]'s constructors stay private to it: no
//! other crate can build a gate, and the compiler says so.

mod release;
mod rust_ci;

use crate::helper_gate::HelperGate;

pub use rust_ci::LINT_TOOLS_ALINT;

/// The config file a key lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFile {
    RustCi,
    Release,
}

impl ConfigFile {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::RustCi => "rust-ci",
            Self::Release => "release",
        }
    }
}

/// A dotted key path (array elements are transparent: `lint.kind` is the `kind` of each
/// `[[lint]]`) and the first `velnor-ci` whose parser accepts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyGate {
    pub file: ConfigFile,
    pub key: &'static str,
    pub value: Option<&'static str>,
    pub filled: bool,
    pub gate: HelperGate,
}

impl KeyGate {
    const fn via(mut self, commit: &'static str) -> Self {
        self.gate = self.gate.via(commit);
        self
    }

    const fn scoped(mut self, scope: &'static str) -> Self {
        self.gate = self.gate.scoped(scope);
        self
    }
}

const fn row(
    file: ConfigFile,
    key: &'static str,
    value: Option<&'static str>,
    filled: bool,
    patch: u64,
) -> KeyGate {
    KeyGate {
        file,
        key,
        value,
        filled,
        gate: HelperGate::config(file.name(), key, value, filled, patch),
    }
}

const fn gate(file: ConfigFile, key: &'static str, patch: u64) -> KeyGate {
    row(file, key, None, false, patch)
}

const fn gate_filled(file: ConfigFile, key: &'static str, patch: u64) -> KeyGate {
    row(file, key, None, true, patch)
}

const fn gate_value(
    file: ConfigFile,
    key: &'static str,
    value: &'static str,
    patch: u64,
) -> KeyGate {
    row(file, key, Some(value), false, patch)
}

/// Every row, `rust-ci.toml` first.
pub fn key_gates() -> impl Iterator<Item = &'static KeyGate> {
    rust_ci::RUST_CI.iter().chain(release::RELEASE)
}
