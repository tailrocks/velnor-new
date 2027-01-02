// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde_json::Value;
use velnor_model::{RepoPath, RepoView, RustCiConfig};
use velnor_render::{
    gitleaks_unhardened, is_rustc_wrapper_key, is_sccache_program, mentions_word, truthy_value,
};

use super::{Error, MISE_TOOL_MBX, MISE_TOOLS, check_env_entries, is_mise_config, refuse, text};

const CARGO_WRAPPER_KEYS: &[&str] = &["rustc-wrapper", "rustc-workspace-wrapper", "linker"];

fn cargo_wrapper_entries(table: &toml::Table) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    if let Some(build) = table.get("build").and_then(toml::Value::as_table) {
        for key in CARGO_WRAPPER_KEYS {
            if let Some(value) = build.get(*key).and_then(toml::Value::as_str) {
                entries.push((format!("build.{key}"), value.to_owned()));
            }
        }
    }
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for (triple, value) in targets {
            let Some(target) = value.as_table() else {
                continue;
            };
            for key in CARGO_WRAPPER_KEYS {
                if let Some(value) = target.get(*key).and_then(toml::Value::as_str) {
                    entries.push((format!("target.{triple}.{key}"), value.to_owned()));
                }
            }
        }
    }
    if let Some(env) = table.get("env").and_then(toml::Value::as_table) {
        for (key, value) in env {
            if is_rustc_wrapper_key(key)
                && let Some(text) = toml_env_value(value)
            {
                entries.push((format!("env.{key}"), text));
            }
        }
    }
    entries
}

pub(super) fn check_cargo_config(path: &RepoPath, content: &str) -> Result<(), Error> {
    let Ok(table) = toml::from_str::<toml::Table>(content) else {
        if content.to_ascii_lowercase().contains("sccache") {
            return Err(refuse(format!(
                "{path} names sccache; RUSTC_WRAPPER=sccache is forbidden because mbx defers to an external wrapper and bypasses its cache"
            )));
        }
        return Ok(());
    };
    for (key, value) in cargo_wrapper_entries(&table) {
        if is_sccache_program(&value) {
            return Err(refuse(format!(
                "{path} sets `{key} = {value:?}`; RUSTC_WRAPPER=sccache is forbidden because mbx defers to an external wrapper and bypasses its cache"
            )));
        }
    }
    Ok(())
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

fn pkl_string_literals(content: &str) -> Vec<(usize, String)> {
    let characters: Vec<char> = content.chars().collect();
    let mut literals = Vec::new();
    let mut index = 0;
    let mut line = 1;
    while index < characters.len() {
        let character = characters[index];
        if character == '/' && characters.get(index + 1) == Some(&'/') {
            while index < characters.len() && characters[index] != '\n' {
                index += 1;
            }
            continue;
        }
        if character == '/' && characters.get(index + 1) == Some(&'*') {
            index += 2;
            while index < characters.len() {
                if characters[index] == '*' && characters.get(index + 1) == Some(&'/') {
                    index += 2;
                    break;
                }
                if characters[index] == '\n' {
                    line += 1;
                }
                index += 1;
            }
            continue;
        }
        if character != '"' {
            if character == '\n' {
                line += 1;
            }
            index += 1;
            continue;
        }
        let start_line = line;
        let triple =
            characters.get(index + 1) == Some(&'"') && characters.get(index + 2) == Some(&'"');
        index += if triple { 3 } else { 1 };
        let mut value = String::new();
        while index < characters.len() {
            let current = characters[index];
            let closes = if triple {
                current == '"'
                    && characters.get(index + 1) == Some(&'"')
                    && characters.get(index + 2) == Some(&'"')
            } else {
                current == '"'
            };
            if closes {
                index += if triple { 3 } else { 1 };
                break;
            }
            if current == '\\' {
                match characters.get(index + 1) {
                    Some('n') => value.push('\n'),
                    Some('t') => value.push('\t'),
                    Some('r') => value.push('\r'),
                    Some('"') => value.push('"'),
                    Some('\\') => value.push('\\'),
                    Some('\n') => line += 1,
                    Some(other) => {
                        value.push('\\');
                        value.push(*other);
                    }
                    None => {}
                }
                index += 2;
                continue;
            }
            if current == '\n' {
                line += 1;
            }
            value.push(current);
            index += 1;
        }
        literals.push((start_line, value));
    }
    literals
}

pub(super) fn check_hk_pkl(content: &str) -> Result<(), Error> {
    for line in content.lines() {
        if mentions_word(line, "prettier") {
            return Err(refuse(
                "hk.pkl runs prettier; the formatter is oxfmt".to_owned(),
            ));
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
    for (number, value) in pkl_string_literals(content) {
        if gitleaks_unhardened(&value) {
            return Err(refuse(format!(
                "hk.pkl:{number} runs gitleaks without --ignore-gitleaks-allow or as a diff-only scan"
            )));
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
