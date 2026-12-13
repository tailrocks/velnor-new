// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::mise_committed::CONFIG;
use super::mise_lock::refuse;
use super::mise_lock_urls::{require_lock_shape, require_release_urls};
use super::mise_registry;
use crate::exec::ExecError;
use velnor_model::{MBX_BACKEND, MBX_TOOL, rust_option_accepted};

const BACKENDS: [&str; 6] = ["aqua", "core", "forgejo", "github", "gitlab", "packslip"];
const TOOL_OPTIONS: [&str; 6] = [
    "components",
    "os",
    "profile",
    "targets",
    "version",
    "workflow",
];
pub(super) const ENV_ALLOWLIST: &[&str] = &[];
const TEMPLATE_MARKERS: [&str; 3] = ["{{", "{%", "{#"];

struct Spec<'a> {
    version: Option<&'a str>,
    options: Option<&'a toml::Table>,
}

fn specs(value: &toml::Value) -> Option<Vec<Spec<'_>>> {
    match value {
        toml::Value::String(version) => Some(vec![Spec {
            version: Some(version),
            options: None,
        }]),
        toml::Value::Table(options) => Some(vec![Spec {
            version: options.get("version").and_then(toml::Value::as_str),
            options: Some(options),
        }]),
        toml::Value::Array(entries) => entries
            .iter()
            .map(specs)
            .collect::<Option<Vec<_>>>()
            .map(|nested| nested.into_iter().flatten().collect()),
        _ => None,
    }
}

fn strings<'a>(value: &'a toml::Value, found: &mut Vec<&'a str>) {
    match value {
        toml::Value::String(text) => found.push(text),
        toml::Value::Array(entries) => entries.iter().for_each(|entry| strings(entry, found)),
        toml::Value::Table(table) => table.values().for_each(|entry| strings(entry, found)),
        _ => {}
    }
}

fn option_allowed(tool: &str, name: &str, value: &toml::Value) -> bool {
    rust_option_accepted(tool, name, value) || (TOOL_OPTIONS.contains(&name) && is_plain(value))
}

fn is_plain(value: &toml::Value) -> bool {
    match value {
        toml::Value::Table(_) => false,
        toml::Value::Array(entries) => entries
            .iter()
            .all(|entry| !matches!(entry, toml::Value::Table(_) | toml::Value::Array(_))),
        _ => true,
    }
}

fn entries(value: &toml::Value) -> Vec<&toml::Table> {
    match value {
        toml::Value::Table(entry) => vec![entry],
        toml::Value::Array(entries) => entries.iter().filter_map(toml::Value::as_table).collect(),
        _ => Vec::new(),
    }
}

fn backend_of(entry: &toml::Table) -> Option<&str> {
    entry.get("backend").and_then(toml::Value::as_str)
}

fn require_supported_backend(key: &str, backend: &str) -> Result<(), ExecError> {
    if backend.contains(['[', ']']) {
        return Err(refuse(&format!(
            "backend '{backend}' of tool '{key}' with inline options"
        )));
    }
    let prefix = backend.split(':').next().unwrap_or_default();
    if !BACKENDS.contains(&prefix) {
        return Err(refuse(&format!("backend '{prefix}' of tool '{key}'")));
    }
    match key.split_once(':') {
        Some((named, _)) if named != prefix => Err(refuse(&format!(
            "backend '{prefix}' of tool '{key}' that differs from its key"
        ))),
        _ => Ok(()),
    }
}

fn require_pinned_row(key: &str) -> Result<&'static [&'static str], ExecError> {
    mise_registry::backends(key)
        .ok_or_else(|| refuse(&format!("tool '{key}' without a pinned registry entry")))
}

fn require_pinned_backend(key: &str, backend: &str) -> Result<(), ExecError> {
    let listed = require_pinned_row(key)?;
    if key.contains(':') && backend != key {
        return Err(refuse(&format!(
            "backend '{backend}' of tool '{key}' that differs from its key"
        )));
    }
    if listed.contains(&backend) {
        return Ok(());
    }
    Err(refuse(&format!(
        "backend '{backend}' of tool '{key}' that is not in its registry list [{}]",
        listed.join(", ")
    )))
}

fn require_supported_lock(lock: &toml::Table) -> Result<(), ExecError> {
    require_lock_shape(lock)?;
    let tools = lock.get("tools").and_then(toml::Value::as_table);
    for (key, value) in tools.into_iter().flatten() {
        if key.contains(':') {
            require_supported_backend(key, key)?;
        }
        let locked = entries(value);
        if locked.is_empty() {
            return Err(without_backend(key));
        }
        for entry in &locked {
            let backend = backend_of(entry).ok_or_else(|| without_backend(key))?;
            require_supported_backend(key, backend)?;
        }
        for backend in locked.iter().filter_map(|entry| backend_of(entry)) {
            require_pinned_backend(key, backend)?;
        }
        for entry in &locked {
            require_release_urls(key, backend_of(entry).unwrap_or_default(), entry)?;
        }
    }
    Ok(())
}

fn without_backend(key: &str) -> ExecError {
    refuse(&format!("tool '{key}' without a backend in mise.lock"))
}

fn require_backend(lock: &toml::Table, key: &str) -> Result<(), ExecError> {
    if key.contains(':') {
        require_supported_backend(key, key)?;
    }
    require_pinned_row(key)?;
    let locked = lock
        .get("tools")
        .and_then(toml::Value::as_table)
        .is_some_and(|tools| tools.contains_key(key));
    if locked {
        Ok(())
    } else {
        Err(without_backend(key))
    }
}

fn require_supported_tool(
    lock: &toml::Table,
    key: &str,
    value: &toml::Value,
) -> Result<(), ExecError> {
    if key.contains(['[', ']']) {
        return Err(refuse(&format!("tool '{key}' with inline options")));
    }
    require_backend(lock, key)?;
    let Some(specs) = specs(value) else {
        return Err(refuse(&format!("tool '{key}' with this value")));
    };
    let listed = value.is_array();
    let mut texts = vec![key];
    for spec in &specs {
        texts.extend(spec.version);
        if let Some(options) = spec.options {
            if let Some(name) = options
                .iter()
                .find(|(name, option)| {
                    !option_allowed(key, name, option)
                        || (listed && rust_option_accepted(key, name, option))
                })
                .map(|(name, _)| name)
            {
                return Err(refuse(&format!("tool option '{name}' of '{key}'")));
            }
            options
                .values()
                .for_each(|option| strings(option, &mut texts));
        }
    }
    match texts
        .iter()
        .find(|text| text.starts_with("path:") || text.contains("file://"))
    {
        Some(text) => Err(refuse(&format!("tool '{key}' source '{text}'"))),
        None => Ok(()),
    }
}

pub(super) fn is_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn require_allowed_env(config: &toml::Table) -> Result<(), ExecError> {
    let env = match config.get("env") {
        None => None,
        Some(toml::Value::Table(env)) => Some(env),
        Some(_) => return Err(refuse("[env] that is not a table")),
    };
    for name in env.into_iter().flat_map(toml::Table::keys) {
        if !is_env_name(name) {
            return Err(refuse(&format!("[env] name '{}'", name.escape_debug())));
        }
        if !ENV_ALLOWLIST.contains(&name.as_str()) {
            return Err(refuse(&format!("[env] name '{name}'")));
        }
    }
    Ok(())
}

fn has_template(text: &str) -> bool {
    TEMPLATE_MARKERS.iter().any(|marker| text.contains(marker))
}

fn holds_template(value: &toml::Value) -> bool {
    let mut found = Vec::new();
    strings(value, &mut found);
    found.into_iter().any(has_template)
}

fn section_entries<'a>(config: &'a toml::Table, section: &str) -> Vec<&'a toml::Table> {
    config.get(section).map_or_default(entries)
}

fn setting_with_template(prefix: &str, settings: &toml::Table) -> Option<String> {
    settings.iter().find_map(|(key, value)| {
        let name = format!("{prefix}{key}");
        match value {
            toml::Value::Table(inner) => setting_with_template(&format!("{name}."), inner),
            _ => (has_template(key) || holds_template(value)).then_some(name),
        }
    })
}

fn require_no_templates(config: &toml::Table) -> Result<(), ExecError> {
    for (section, label) in [("env", "[env]"), ("vars", "[vars]")] {
        for (name, value) in section_entries(config, section).into_iter().flatten() {
            if has_template(name) {
                return Err(refuse(&format!(
                    "{label} name '{name}' with template syntax"
                )));
            }
            if holds_template(value) {
                return Err(refuse(&format!(
                    "{label} value of '{name}' with template syntax"
                )));
            }
        }
    }
    let settings = config.get("settings").and_then(toml::Value::as_table);
    if let Some(name) = settings.and_then(|settings| setting_with_template("", settings)) {
        return Err(refuse(&format!(
            "[settings] key '{name}' with template syntax"
        )));
    }
    let tools = config.get("tools").and_then(toml::Value::as_table);
    for (key, value) in tools.into_iter().flatten() {
        if has_template(key) {
            return Err(refuse(&format!("tool '{key}' with template syntax")));
        }
        for spec in specs(value).into_iter().flatten() {
            let found = match spec.options {
                Some(options) => options
                    .iter()
                    .find(|(_, option)| holds_template(option))
                    .map(|(name, _)| name.as_str()),
                None => spec
                    .version
                    .filter(|version| has_template(version))
                    .map(|_| "version"),
            };
            if let Some(name) = found {
                return Err(refuse(&format!(
                    "tool option '{name}' of '{key}' with template syntax"
                )));
            }
        }
    }
    Ok(())
}

pub(super) fn require_pinned_mbx(
    config: &toml::Table,
    lock: &toml::Table,
) -> Result<(), ExecError> {
    let declared = config
        .get("tools")
        .and_then(toml::Value::as_table)
        .is_some_and(|tools| tools.contains_key(MBX_TOOL));
    if !declared {
        return Err(refuse(&format!(
            "MBX routing without tool '{MBX_TOOL}' in {CONFIG}"
        )));
    }
    let locked = lock
        .get("tools")
        .and_then(toml::Value::as_table)
        .and_then(|tools| tools.get(MBX_TOOL));
    for entry in locked.map(entries).into_iter().flatten() {
        let backend = backend_of(entry).unwrap_or_default();
        if backend != MBX_BACKEND {
            return Err(refuse(&format!(
                "backend '{backend}' of tool '{MBX_TOOL}' for MBX routing"
            )));
        }
    }
    Ok(())
}

pub(super) fn require_supported_values(
    config: &toml::Table,
    lock: &toml::Table,
) -> Result<(), ExecError> {
    require_no_templates(config)?;
    require_allowed_env(config)?;
    require_supported_lock(lock)?;
    let tools = config.get("tools").and_then(toml::Value::as_table);
    for (key, value) in tools.into_iter().flatten() {
        require_supported_tool(lock, key, value)?;
    }
    Ok(())
}
