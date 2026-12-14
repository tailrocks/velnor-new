// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! One table of the config keys `velnor-ci` reads, each with the first release that parses it.
//!
//! A `velnor-ci` older than a key's row fails on the repository's config at run time, so
//! generation refuses the pin when the key is written. A test walks the parsers' own key lists
//! and fails when a key has no row, so a new key cannot land without a gate.
//!
//! A row is plain data. Only `helper_gate` turns rows into gates, so a row written here and left out
//! of the lists below is inert, and no code outside that module can build a gate.

#[rustfmt::skip]
mod release;
#[rustfmt::skip]
mod rust_ci;

use crate::helper_gate::{Commit, GateId, HelperGate};

pub use crate::helper_gate::key_gates;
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

/// The data of one key's gate, before `helper_gate` makes it one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyRow {
    file: ConfigFile,
    key: &'static str,
    value: Option<&'static str>,
    filled: bool,
    patch: u64,
    scope: Option<&'static str>,
    commit: Option<Commit>,
}

impl KeyRow {
    const fn via(mut self, commit: &'static str) -> Self {
        self.commit = Some(Commit::new(commit));
        self
    }

    const fn scoped(mut self, scope: &'static str) -> Self {
        self.scope = Some(scope);
        self
    }

    #[must_use]
    pub const fn id(&self) -> GateId {
        GateId::Config {
            file: self.file.name(),
            key: self.key,
            value: self.value,
            filled: self.filled,
            scope: self.scope,
        }
    }

    pub(crate) const fn file(&self) -> ConfigFile {
        self.file
    }

    pub(crate) const fn key(&self) -> &'static str {
        self.key
    }

    pub(crate) const fn value(&self) -> Option<&'static str> {
        self.value
    }

    pub(crate) const fn filled(&self) -> bool {
        self.filled
    }

    pub(crate) const fn patch(&self) -> u64 {
        self.patch
    }

    pub(crate) const fn scope(&self) -> Option<&'static str> {
        self.scope
    }

    pub(crate) const fn commit(&self) -> Option<Commit> {
        self.commit
    }
}

const fn row(
    file: ConfigFile,
    key: &'static str,
    value: Option<&'static str>,
    filled: bool,
    patch: u64,
) -> KeyRow {
    KeyRow {
        file,
        key,
        value,
        filled,
        patch,
        scope: None,
        commit: None,
    }
}

const fn gate(file: ConfigFile, key: &'static str, patch: u64) -> KeyRow {
    row(file, key, None, false, patch)
}

const fn gate_filled(file: ConfigFile, key: &'static str, patch: u64) -> KeyRow {
    row(file, key, None, true, patch)
}

const fn gate_value(
    file: ConfigFile,
    key: &'static str,
    value: &'static str,
    patch: u64,
) -> KeyRow {
    row(file, key, Some(value), false, patch)
}

/// Every row, `rust-ci.toml` first.
pub(crate) fn rows() -> impl Iterator<Item = &'static KeyRow> {
    rust_ci::RUST_CI.iter().chain(release::RELEASE)
}
