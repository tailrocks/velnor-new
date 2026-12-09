// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::mise_lock::refuse;
use super::mise_registry::{is_segment, sources};
use crate::exec::ExecError;

const FORBIDDEN: [char; 6] = [';', '%', '\\', '?', '#', '@'];
const RELEASES: &str = "/releases/download/";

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
            toml::Value::Table(inner) => require_urls(inner, key, download, api)?,
            toml::Value::Array(items) => {
                for inner in items.iter().filter_map(toml::Value::as_table) {
                    require_urls(inner, key, download, api)?;
                }
            }
            toml::Value::String(text)
                if name.starts_with("url") && !has_shape(name, text, allowed) =>
            {
                return Err(refuse(&format!(
                    "lock {name} '{}' of tool '{key}' outside [{}]",
                    text.escape_debug(),
                    allowed.join(", ")
                )));
            }
            _ if name.starts_with("url") && !value.is_str() => {
                return Err(refuse(&format!(
                    "lock {name} of tool '{key}' with this value"
                )));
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
    require_urls(entry, key, &allowed.download, &allowed.api)
}
