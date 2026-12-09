// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! One table of the config keys `velnor-ci` reads, each with the first release that parses it.
//!
//! A `velnor-ci` older than a key's row fails on the repository's config at run time, so
//! generation refuses the pin when the key is written. A test walks the parsers' own key lists
//! and fails when a key has no row, so a new key cannot land without a gate.

mod release;
mod rust_ci;

use velnor_model::helper_gate::HelperGate;
use velnor_model::helper_gates::{PRIVATE_HANDOFF_HELPER, PRIVATE_SOURCES_HELPER};
use velnor_model::{HelperVersion, RELEASE_CONFIG_PATH, RepoPath, RepoView};
use velnor_rust::CONFIG_PATH;

use crate::GenerateError;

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

    #[must_use]
    pub fn path(self) -> RepoPath {
        match self {
            Self::RustCi => CONFIG_PATH,
            Self::Release => RELEASE_CONFIG_PATH,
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
    #[must_use]
    pub const fn via(mut self, commit: &'static str) -> Self {
        self.gate = self.gate.via(commit);
        self
    }

    #[must_use]
    pub const fn scoped(mut self, scope: &'static str) -> Self {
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

fn filled(value: &toml::Value, segments: &[&str]) -> bool {
    match (value, segments.split_first()) {
        (toml::Value::Array(items), None) => !items.is_empty(),
        (toml::Value::Array(items), _) => items.iter().any(|item| filled(item, segments)),
        (toml::Value::Table(table), Some((head, rest))) => {
            table.get(*head).is_some_and(|inner| filled(inner, rest))
        }
        _ => false,
    }
}

fn written(value: &toml::Value, segments: &[&str], expected: Option<&str>) -> bool {
    match (value, segments.split_first()) {
        (toml::Value::Array(items), None) if expected.is_some() => {
            items.iter().any(|item| written(item, segments, expected))
        }
        (_, None) => expected.is_none_or(|wanted| value.as_str() == Some(wanted)),
        (toml::Value::Table(table), Some((head, rest))) => table
            .get(*head)
            .is_some_and(|inner| written(inner, rest, expected)),
        (toml::Value::Array(items), _) => {
            items.iter().any(|item| written(item, segments, expected))
        }
        _ => false,
    }
}

/// The row with the newest `first` among the keys the repository's config writes, ignoring the
/// rows `skip` accepts.
///
/// Presence decides, not the value: an old `velnor-ci` rejects `sparse_checkout = false` too.
fn newest(view: &RepoView, skip: impl Fn(&KeyGate) -> bool) -> Option<&'static KeyGate> {
    let mut newest: Option<&KeyGate> = None;
    for file in [ConfigFile::RustCi, ConfigFile::Release] {
        let Some(bytes) = view.files.get(&file.path()) else {
            continue;
        };
        let Ok(table) = std::str::from_utf8(bytes)
            .map_err(drop)
            .and_then(|text| toml::from_str::<toml::Table>(text).map_err(drop))
        else {
            continue;
        };
        let root = toml::Value::Table(table);
        for row in key_gates().filter(|row| row.file == file && !skip(row)) {
            let segments: Vec<&str> = row.key.split('.').collect();
            let present = if row.gate.id() == rust_ci::LINT_TOOLS_ALINT.gate.id() {
                root.get("lint")
                    .and_then(toml::Value::as_array)
                    .is_some_and(|entries| {
                        entries.iter().any(|entry| {
                            entry.get("kind").and_then(toml::Value::as_str) == Some("alint")
                                && entry.get("tools").is_some()
                        })
                    })
            } else {
                written(&root, &segments, row.value)
            };
            if present
                && (!row.filled || filled(&root, &segments))
                && newest.is_none_or(|best| row.gate.first() > best.gate.first())
            {
                newest = Some(row);
            }
        }
    }
    newest
}

fn writes_private_sources(view: &RepoView) -> bool {
    view.files
        .get(&ConfigFile::RustCi.path())
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .and_then(|text| toml::from_str::<toml::Table>(text).ok())
        .is_some_and(|table| table.contains_key("private_sources"))
}

fn writes_private_handoff(view: &RepoView) -> bool {
    view.files
        .get(&ConfigFile::RustCi.path())
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .and_then(|text| toml::from_str::<toml::Table>(text).ok())
        .and_then(|table| {
            table
                .get("private_sources")
                .and_then(toml::Value::as_table)
                .cloned()
        })
        .is_some_and(|sources| {
            sources.contains_key("environment") && sources.contains_key("signing_public_key")
        })
}

#[must_use]
pub fn required_helper(view: &RepoView) -> Option<(u64, u64, u64)> {
    newest(view, |_| false)
        .map(|row| row.gate.first())
        .max(writes_private_sources(view).then_some(PRIVATE_SOURCES_HELPER.first()))
        .max(writes_private_handoff(view).then_some(PRIVATE_HANDOFF_HELPER.first()))
}

/// Refuses a pin older than the newest key the repository's config writes.
pub fn check_config_keys(view: &RepoView, pinned: &HelperVersion) -> Result<(), GenerateError> {
    match newest(view, |row| pinned.at_least(row.gate)) {
        Some(row) => Err(GenerateError::ConfigKeyHelperTooOld {
            file: row.file.path().to_string(),
            key: row.key,
            value: row.value,
            first: row.gate.first(),
            pinned: pinned.clone(),
        }),
        None => Ok(()),
    }
}
