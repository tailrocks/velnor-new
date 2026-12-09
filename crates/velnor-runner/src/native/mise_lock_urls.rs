// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use url::Url;

use super::mise_lock::refuse;
use super::mise_registry::sources;
use crate::exec::ExecError;

fn is_under(text: &str, prefixes: &[String]) -> bool {
    Url::parse(text).is_ok_and(|url| {
        prefixes
            .iter()
            .any(|prefix| url.as_str().starts_with(prefix.as_str()))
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
            toml::Value::String(text) if name.starts_with("url") && !is_under(text, allowed) => {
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
