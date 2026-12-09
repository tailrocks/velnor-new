// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;
use std::sync::OnceLock;

use crate::key_gates::{KeyGate, KeyRow, rows};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GateId {
    Name(&'static str),
    Config {
        file: &'static str,
        key: &'static str,
        value: Option<&'static str>,
        filled: bool,
        scope: Option<&'static str>,
    },
}

impl fmt::Display for GateId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(name) => f.write_str(name),
            Self::Config {
                file,
                key,
                value,
                filled,
                scope,
            } => {
                write!(f, "{file}:{key}")?;
                if let Some(value) = value {
                    write!(f, "={value}")?;
                }
                if *filled {
                    f.write_str("+filled")?;
                }
                if let Some(scope) = scope {
                    write!(f, "@{scope}")?;
                }
                Ok(())
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Commit(&'static str);

impl Commit {
    /// # Panics
    ///
    /// Panics when `hex` is not 7 to 40 lowercase hex digits; in a `const` item that is a compile error.
    #[must_use]
    pub const fn new(hex: &'static str) -> Self {
        assert!(
            is_commit(hex.as_bytes()),
            "a commit is 7 to 40 lowercase hex digits"
        );
        Self(hex)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

#[must_use]
pub const fn is_commit(bytes: &[u8]) -> bool {
    if bytes.len() < 7 || bytes.len() > 40 {
        return false;
    }
    let mut index = 0;
    while index < bytes.len() {
        if !matches!(bytes[index], b'0'..=b'9' | b'a'..=b'f') {
            return false;
        }
        index += 1;
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HelperGate {
    id: GateId,
    patch: u64,
    via: Option<Commit>,
}

impl HelperGate {
    #[must_use]
    const fn named(id: &'static str, patch: u64) -> Self {
        Self {
            id: GateId::Name(id),
            patch,
            via: None,
        }
    }

    #[must_use]
    const fn config(
        file: &'static str,
        key: &'static str,
        value: Option<&'static str>,
        filled: bool,
        patch: u64,
    ) -> Self {
        Self {
            id: GateId::Config {
                file,
                key,
                value,
                filled,
                scope: None,
            },
            patch,
            via: None,
        }
    }

    #[must_use]
    const fn scoped(mut self, scope: &'static str) -> Self {
        if let GateId::Config {
            scope: ref mut slot,
            ..
        } = self.id
        {
            *slot = Some(scope);
        }
        self
    }

    #[must_use]
    const fn via(mut self, commit: &'static str) -> Self {
        self.via = Some(Commit::new(commit));
        self
    }

    #[must_use]
    pub const fn first(&self) -> (u64, u64, u64) {
        (0, 1, self.patch)
    }

    #[must_use]
    pub fn version(&self) -> String {
        format!("0.1.{}", self.patch)
    }

    #[must_use]
    pub const fn patch(&self) -> u64 {
        self.patch
    }

    #[must_use]
    pub const fn id(&self) -> GateId {
        self.id
    }

    #[must_use]
    pub const fn commit(&self) -> Option<Commit> {
        self.via
    }
}

fn convert(row: &KeyRow) -> KeyGate {
    let mut gate = HelperGate::config(
        row.file().name(),
        row.key(),
        row.value(),
        row.filled(),
        row.patch(),
    );
    if let Some(scope) = row.scope() {
        gate = gate.scoped(scope);
    }
    if let Some(commit) = row.commit() {
        gate = gate.via(commit.as_str());
    }
    KeyGate {
        file: row.file(),
        key: row.key(),
        value: row.value(),
        filled: row.filled(),
        gate,
    }
}

/// Every config key's gate, `rust-ci.toml` first. The rows are plain data; this is the only place
/// that turns one into a gate.
pub fn key_gates() -> impl Iterator<Item = &'static KeyGate> {
    static GATES: OnceLock<Vec<KeyGate>> = OnceLock::new();
    GATES.get_or_init(|| rows().map(convert).collect()).iter()
}

#[rustfmt::skip]
pub mod helper_gates;
