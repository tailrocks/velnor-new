// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! One table of the config keys `velnor-ci` reads, each with the first release that parses it.
//!
//! A `velnor-ci` older than a key's row fails on the repository's config at run time, so
//! generation refuses the pin when the key is written. A test walks the parsers' own key lists
//! and fails when a key has no row, so a new key cannot land without a gate.

mod release;
mod rust_ci;

use velnor_model::{
    HelperVersion, PRIVATE_CACHE_RECHECK_HELPER, PRIVATE_SOURCES_HELPER, RELEASE_CONFIG_PATH,
    RepoPath, RepoView,
};
use velnor_rust::CONFIG_PATH;

use crate::{FILE_TASK_HELPER, GenerateError};

/// The config file a key lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFile {
    RustCi,
    Release,
}

impl ConfigFile {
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
    pub first: (u64, u64, u64),
    pub filled: bool,
}

const fn gate(file: ConfigFile, key: &'static str, first: (u64, u64, u64)) -> KeyGate {
    KeyGate {
        file,
        key,
        value: None,
        first,
        filled: false,
    }
}

const fn gate_filled(file: ConfigFile, key: &'static str, first: (u64, u64, u64)) -> KeyGate {
    KeyGate {
        file,
        key,
        value: None,
        first,
        filled: true,
    }
}

const fn gate_untagged(file: ConfigFile, key: &'static str, first: (u64, u64, u64)) -> KeyGate {
    gate(file, key, first)
}

const fn gate_value(
    file: ConfigFile,
    key: &'static str,
    value: &'static str,
    first: (u64, u64, u64),
) -> KeyGate {
    KeyGate {
        file,
        key,
        value: Some(value),
        first,
        filled: false,
    }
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
            let present = if row.key == "lint.tools" && row.first == (0, 1, 126) {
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
                && newest.is_none_or(|best| row.first > best.first)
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

fn writes_file_task(view: &RepoView) -> bool {
    view.files
        .get(&ConfigFile::RustCi.path())
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .and_then(|text| toml::from_str::<toml::Table>(text).ok())
        .and_then(|table| table.get("lint").and_then(toml::Value::as_array).cloned())
        .is_some_and(|lints| {
            lints.iter().any(|lint| {
                lint.get("kind").and_then(toml::Value::as_str) == Some("mise-task")
                    && lint
                        .get("task")
                        .and_then(toml::Value::as_str)
                        .is_some_and(|task| task.starts_with("./"))
            })
        })
}

#[must_use]
pub fn required_helper(view: &RepoView) -> Option<(u64, u64, u64)> {
    newest(view, |_| false)
        .map(|row| row.first)
        .max(writes_private_sources(view).then_some(PRIVATE_SOURCES_HELPER))
        .max(writes_private_handoff(view).then_some(PRIVATE_CACHE_RECHECK_HELPER))
        .max(writes_file_task(view).then_some(FILE_TASK_HELPER))
}

/// Refuses a pin older than the newest key the repository's config writes.
pub fn check_config_keys(view: &RepoView, pinned: &HelperVersion) -> Result<(), GenerateError> {
    match newest(view, |row| pinned.at_least(row.first)) {
        Some(row) => Err(GenerateError::ConfigKeyHelperTooOld {
            file: row.file.path().to_string(),
            key: row.key,
            value: row.value,
            first: row.first,
            pinned: pinned.clone(),
        }),
        None => Ok(()),
    }
}
