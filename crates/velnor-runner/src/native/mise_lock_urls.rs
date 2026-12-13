// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::mise_lock::refuse;
use super::mise_registry::{is_segment, sources};
use crate::exec::ExecError;

const FORBIDDEN: [char; 6] = [';', '%', '\\', '?', '#', '@'];
const RELEASES: &str = "/releases/download/";
const LOCK_KEYS: [&str; 2] = ["lockfile_version", "tools"];
const ENTRY_FIELDS: [&str; 4] = ["backend", "specifiers", "unsupported_platforms", "version"];
const OPTION_FIELDS: [&str; 3] = ["components", "profile", "targets"];
const PLATFORM_PREFIX: &str = "platforms.";
const PLATFORM_FIELDS: [&str; 7] = [
    "checksum",
    "checksum_source",
    "provenance",
    "repository_ids",
    "signer",
    "url",
    "url_api",
];

fn has_shape(name: &str, text: &str, prefixes: &[String]) -> bool {
    !text.contains(FORBIDDEN)
        && prefixes.iter().any(|prefix| {
            text.strip_prefix(prefix.as_str()).is_some_and(|rest| {
                let segments: Vec<&str> = rest.split('/').collect();
                segments.iter().all(|segment| is_segment(segment))
                    && match name {
                        "url_api" => {
                            segments.len() == 1
                                && segments[0].bytes().all(|byte| byte.is_ascii_digit())
                        }
                        _ if prefix.ends_with(RELEASES) => segments.len() == 2,
                        _ => true,
                    }
            })
        })
}

fn is_url_key(name: &str) -> bool {
    name.as_bytes()
        .get(..3)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"url"))
}

fn require_urls(
    table: &toml::Table,
    key: &str,
    download: &[String],
    api: &[String],
) -> Result<(), ExecError> {
    for (name, value) in table {
        let allowed: &[String] = match name.as_str() {
            "url" => download,
            "url_api" => api,
            _ => &[],
        };
        match value {
            toml::Value::String(text) if is_url_key(name) && !has_shape(name, text, allowed) => {
                return Err(refuse(&format!(
                    "lock {name} '{}' of tool '{key}' outside [{}]",
                    text.escape_debug(),
                    allowed.join(", ")
                )));
            }
            toml::Value::String(_) => {}
            _ if is_url_key(name) => {
                return Err(refuse(&format!(
                    "lock {name} of tool '{key}' with this value"
                )));
            }
            toml::Value::Table(inner) => require_urls(inner, key, download, api)?,
            toml::Value::Array(items) => {
                for inner in items.iter().filter_map(toml::Value::as_table) {
                    require_urls(inner, key, download, api)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn require_release_urls(
    key: &str,
    backend: &str,
    entry: &toml::Table,
) -> Result<(), ExecError> {
    let allowed = sources(backend);
    require_urls(entry, key, &allowed.download, &allowed.api)?;
    require_entry_shape(key, entry)
}

fn field_refusal(what: &str, name: &str, key: &str) -> ExecError {
    refuse(&format!("lock {what} '{name}' of tool '{key}'"))
}

fn require_fields(
    table: &toml::Table,
    allowed: &[&str],
    what: &str,
    key: &str,
) -> Result<(), ExecError> {
    match table.keys().find(|name| !allowed.contains(&name.as_str())) {
        Some(name) => Err(field_refusal(what, name, key)),
        None => Ok(()),
    }
}

fn require_entry_shape(key: &str, entry: &toml::Table) -> Result<(), ExecError> {
    for (name, value) in entry {
        match (name.as_str(), value) {
            ("options", toml::Value::Table(table)) => {
                require_fields(table, &OPTION_FIELDS, "option", key)?;
            }
            (_, toml::Value::Table(table)) if name.starts_with(PLATFORM_PREFIX) => {
                require_fields(table, &PLATFORM_FIELDS, "platform field", key)?;
            }
            (_, value) if ENTRY_FIELDS.contains(&name.as_str()) && !value.is_table() => {}
            _ => return Err(field_refusal("field", name, key)),
        }
    }
    Ok(())
}

pub(super) fn require_lock_shape(lock: &toml::Table) -> Result<(), ExecError> {
    match lock.iter().find(|(name, value)| {
        !LOCK_KEYS.contains(&name.as_str()) || (*name == "lockfile_version" && !is_scalar(value))
    }) {
        Some((name, _)) => Err(refuse(&format!("lock top-level key '{name}'"))),
        None => Ok(()),
    }
}

fn is_scalar(value: &toml::Value) -> bool {
    !value.is_table() && !value.is_array()
}
