// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! Policy checks on configuration files: Cargo configuration, mise pins,
//! package manifests, `hk.pkl` and oxlint version parity.

use std::collections::BTreeSet;

use serde_json::Value;
use velnor_model::{RepoPath, RepoView, RustCiConfig};

use super::gitleaks::{diff_only_gitleaks, gitleaks_scan};
use super::{Error, MISE_TOOL_MBX, MISE_TOOLS, is_mise_config, refuse, text};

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
            && is_sccache(&value)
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

fn is_sccache(value: &str) -> bool {
    value
        .split_whitespace()
        .next()
        .and_then(|program| program.rsplit('/').next())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("sccache") || name.eq_ignore_ascii_case("sccache.exe")
        })
}

pub(super) fn check_mise_config(path: &RepoPath, bytes: &[u8]) -> Result<(), Error> {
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
        for key in ["TSRS_FAST", "OXLINT_TSRS_FAST"] {
            if let Some(value) = env.get(key).and_then(toml::Value::as_str)
                && is_truthy(value)
            {
                return Err(refuse(format!(
                    "{path} sets {key}={value:?}; TSRS_FAST=1 is refused on CI gates (oxc-project/tsrs#1481)"
                )));
            }
        }
        if env.contains_key("MBX_LINKER_DEFAULT") {
            return Err(refuse(format!(
                "{path} sets MBX_LINKER_DEFAULT; mbx 2.7.1 ignores it, use MBX_LINKER (or set `linker` in .velnor/rust-ci.toml: {})",
                RustCiConfig::LINKER_SYNTAX
            )));
        }
    }
    Ok(())
}

pub(super) fn is_truthy(value: &str) -> bool {
    matches!(value.trim(), "1" | "true" | "yes" | "on")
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

pub(super) fn check_hk_pkl(content: &str) -> Result<(), Error> {
    if mentions_prettier(content) {
        return Err(refuse(
            "hk.pkl runs prettier; the formatter is oxfmt".to_owned(),
        ));
    }
    for (number, line) in content.lines().enumerate() {
        if gitleaks_scan(line)
            && (!line.contains("--ignore-gitleaks-allow") || diff_only_gitleaks(line))
        {
            return Err(refuse(format!(
                "hk.pkl:{} runs gitleaks without --ignore-gitleaks-allow or as a diff-only scan",
                number + 1
            )));
        }
    }
    if content.contains("TSRS_FAST")
        && content.lines().any(|line| {
            line.contains("TSRS_FAST")
                && line
                    .split_once('=')
                    .is_some_and(|(_, value)| is_truthy(value.trim().trim_matches('"')))
        })
    {
        return Err(refuse(
            "hk.pkl sets TSRS_FAST=1; TSRS_FAST=1 is refused on CI gates (oxc-project/tsrs#1481)"
                .to_owned(),
        ));
    }
    Ok(())
}

pub(super) fn mentions_word(command: &str, word: &str) -> bool {
    command
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/' | '.')))
        .any(|token| {
            token == word
                || token
                    .rsplit('/')
                    .next()
                    .is_some_and(|name| name == word || name.starts_with(&format!("{word}-")))
        })
}

fn mentions_prettier(content: &str) -> bool {
    content.lines().any(|line| mentions_word(line, "prettier"))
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
