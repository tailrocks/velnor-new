// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde_json::Value;
use velnor_model::{RepoPath, RepoView, RustCiConfig};
use velnor_render::{gitleaks_unhardened, is_sccache_program, mentions_word, truthy_value};

use super::{Error, MISE_TOOL_MBX, MISE_TOOLS, check_env_entries, is_mise_config, refuse, text};

pub(super) fn check_cargo_config(path: &RepoPath, content: &str) -> Result<(), Error> {
    let Ok(table) = toml::from_str::<toml::Table>(content) else {
        if content.to_ascii_lowercase().contains("sccache") {
            return Err(refuse(format!(
                "{path} names sccache; RUSTC_WRAPPER=sccache is forbidden because mbx defers to an external wrapper and bypasses its cache"
            )));
        }
        return Ok(());
    };
    let wrapper = |key: &str| -> Option<String> {
        let from_build = table
            .get("build")
            .and_then(toml::Value::as_table)
            .and_then(|build| build.get(key))
            .and_then(toml::Value::as_str)
            .map(str::to_owned);
        let from_env = table
            .get("env")
            .and_then(toml::Value::as_table)
            .and_then(|env| env.get(&env_key(key)))
            .and_then(|entry| match entry {
                toml::Value::String(value) => Some(value.clone()),
                toml::Value::Table(table) => table
                    .get("value")
                    .and_then(toml::Value::as_str)
                    .map(str::to_owned),
                _ => None,
            });
        from_build.or(from_env)
    };
    for key in ["rustc-wrapper", "rustc-workspace-wrapper"] {
        if let Some(value) = wrapper(key)
            && is_sccache_program(&value)
        {
            return Err(refuse(format!(
                "{path} sets `{key} = {value:?}`; RUSTC_WRAPPER=sccache is forbidden because mbx defers to an external wrapper and bypasses its cache"
            )));
        }
    }
    if content.to_ascii_lowercase().contains("sccache") {
        return Err(refuse(format!(
            "{path} names sccache; RUSTC_WRAPPER=sccache is forbidden because mbx defers to an external wrapper and bypasses its cache"
        )));
    }
    Ok(())
}

fn env_key(key: &str) -> String {
    key.replace('-', "_").to_ascii_uppercase()
}

fn toml_env_value(value: &toml::Value) -> Option<String> {
    match value {
        toml::Value::String(text) => Some(text.clone()),
        toml::Value::Integer(number) => Some(number.to_string()),
        toml::Value::Boolean(flag) => Some(flag.to_string()),
        toml::Value::Float(number) => Some(number.to_string()),
        toml::Value::Table(table) => table.get("value").and_then(toml_env_value),
        _ => None,
    }
}

pub(super) fn check_mise_config(
    path: &RepoPath,
    bytes: &[u8],
    oxlint_threads: u16,
) -> Result<(), Error> {
    if let Ok(Some(requests)) = velnor_rust::tool_requests(bytes, MISE_TOOL_MBX) {
        for request in &requests {
            if !RustCiConfig::mbx_version_supported(&request.version) {
                return Err(refuse(format!(
                    "{path} pins {MISE_TOOL_MBX} {}; velnor-gen requires >= 2.7.0 (GHSA-wv47-h4rq-3qh3 and #1417; target 2.7.1)",
                    request.version
                )));
            }
        }
    }
    for (tool, floor) in MISE_TOOLS {
        if let Ok(Some(requests)) = velnor_rust::tool_requests(bytes, tool) {
            for request in &requests {
                let supported = match *tool {
                    "tsrs" => RustCiConfig::tsrs_version_supported(&request.version),
                    _ => RustCiConfig::oxlint_tsgolint_version_supported(&request.version),
                };
                if !supported {
                    return Err(refuse(format!(
                        "{path} pins {tool} {}; velnor-gen requires >= {floor} on CI gates",
                        request.version
                    )));
                }
            }
        }
    }
    if let Ok(table) = toml::from_str::<toml::Table>(&text(bytes))
        && let Some(env) = table.get("env").and_then(toml::Value::as_table)
    {
        let entries: Vec<(String, String)> = env
            .iter()
            .filter_map(|(key, value)| toml_env_value(value).map(|value| (key.clone(), value)))
            .collect();
        check_env_entries(&format!("{path} [env]"), &entries, oxlint_threads)?;
    }
    Ok(())
}

pub(super) fn check_package_json(path: &RepoPath, content: &str) -> Result<(), Error> {
    let Ok(document) = serde_json::from_str::<Value>(content) else {
        return Ok(());
    };
    for section in ["dependencies", "devDependencies", "optionalDependencies"] {
        if let Some(entries) = document.get(section).and_then(Value::as_object)
            && (entries.contains_key("prettier")
                || entries.contains_key("prettier-plugin-tailwindcss"))
        {
            return Err(refuse(format!(
                "{path} depends on prettier; the formatter is oxfmt (remove prettier and pin oxfmt)"
            )));
        }
    }
    if let Some(scripts) = document.get("scripts").and_then(Value::as_object) {
        for (name, command) in scripts {
            if command
                .as_str()
                .is_some_and(|command| mentions_word(command, "prettier"))
            {
                return Err(refuse(format!(
                    "{path} script {name:?} runs prettier; the formatter is oxfmt"
                )));
            }
        }
    }
    Ok(())
}

fn line_sets_truthy(line: &str, key: &str) -> bool {
    let Some((_, rest)) = line.split_once(key) else {
        return false;
    };
    let value = rest
        .trim_start_matches(|character: char| {
            character.is_whitespace() || matches!(character, ']' | ':' | '=' | '"' | '\'')
        })
        .split(|character: char| {
            character.is_whitespace() || matches!(character, '"' | '\'' | ',' | '}' | ';')
        })
        .next()
        .unwrap_or_default();
    truthy_value(value)
}

pub(super) fn check_hk_pkl(content: &str) -> Result<(), Error> {
    for (number, line) in content.lines().enumerate() {
        if mentions_word(line, "prettier") {
            return Err(refuse(
                "hk.pkl runs prettier; the formatter is oxfmt".to_owned(),
            ));
        }
        if gitleaks_unhardened(line) {
            return Err(refuse(format!(
                "hk.pkl:{} runs gitleaks without --ignore-gitleaks-allow or as a diff-only scan",
                number + 1
            )));
        }
        if (line.contains("TSRS_FAST") || line.contains("OXLINT_TSRS_FAST"))
            && (line_sets_truthy(line, "TSRS_FAST") || line_sets_truthy(line, "OXLINT_TSRS_FAST"))
        {
            return Err(refuse(
                "hk.pkl sets TSRS_FAST=1; TSRS_FAST=1 is refused on CI gates (oxc-project/tsrs#1481)"
                    .to_owned(),
            ));
        }
    }
    Ok(())
}

pub(super) fn check_oxlint_parity(
    view: &RepoView,
    packages: &[(&RepoPath, &Vec<u8>)],
) -> Result<(), Error> {
    let mut mise_versions: BTreeSet<String> = BTreeSet::new();
    for (path, bytes) in &view.files {
        if is_mise_config(path.as_str())
            && let Ok(Some(requests)) = velnor_rust::tool_requests(bytes, "oxlint")
        {
            for request in requests {
                mise_versions.insert(normalize_version(&request.version));
            }
        }
    }
    if mise_versions.is_empty() {
        return Ok(());
    }
    for (path, bytes) in packages {
        let Ok(document) = serde_json::from_str::<Value>(&text(bytes)) else {
            continue;
        };
        for section in ["dependencies", "devDependencies", "optionalDependencies"] {
            let Some(version) = document
                .get(section)
                .and_then(Value::as_object)
                .and_then(|entries| entries.get("oxlint"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let package_version = normalize_version(version);
            if !mise_versions.contains(&package_version) {
                let mise_list: Vec<&str> = mise_versions.iter().map(String::as_str).collect();
                return Err(refuse(format!(
                    "{path} pins oxlint {version} while mise.toml pins oxlint {}; keep one oxlint version in both",
                    mise_list.join(", ")
                )));
            }
        }
    }
    Ok(())
}

fn normalize_version(version: &str) -> String {
    version
        .trim()
        .trim_start_matches(['^', '~', '=', '>', '<', 'v'])
        .to_owned()
}
