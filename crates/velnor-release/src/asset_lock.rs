// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use toml::{Table, Value};
use velnor_model::{MisePlatform, ToolPins};

use crate::asset::{AssetPlan, MAX_ASSET_RUN_CHARACTERS};
use crate::build_lock::{digits, plain, row, sha256};
use crate::build_tools::{AssetBuildTools, exact, render_build_files, single};
use crate::error::ReleaseError;
use crate::error_asset::AssetProblem;

const ALLOWED_BACKENDS: &[&str] = &["aqua", "core", "forgejo", "github", "gitlab", "packslip"];
const ALLOWED_PROVENANCE: &[&str] = &["cosign", "github-attestations", "minisign", "slsa"];
const GITHUB_API_REPOS: &str = "https://api.github.com/repos/";
const SIGSTORE_OIDC_HTTPS: &str = "sigstore-oidc:https://";

fn origin(tool: &str, field: &str, value: &str) -> ReleaseError {
    ReleaseError::BuildToolOrigin {
        tool: tool.to_owned(),
        field: field.to_owned(),
        value: value.to_owned(),
    }
}

fn valid_backend(key: &str, backend: &str) -> bool {
    let clean = !backend.is_empty()
        && !backend.chars().any(|ch| {
            ch.is_control() || ch.is_whitespace() || matches!(ch, '[' | ']' | '"' | '\'' | '\\')
        });
    let prefix = backend.split(':').next().unwrap_or_default();
    clean && ALLOWED_BACKENDS.contains(&prefix) && (!key.contains(':') || backend == key)
}

fn valid_https_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if url.chars().any(|ch| {
        ch.is_control()
            || ch.is_whitespace()
            || matches!(ch, ';' | '%' | '\\' | '?' | '#' | '@' | '"' | '\'')
    }) {
        return false;
    }
    let Some((host, path)) = rest.split_once('/') else {
        return false;
    };
    let valid_host = !host.is_empty()
        && !host.starts_with(['.', '-'])
        && !host.ends_with(['.', '-'])
        && !host.contains("..")
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'));
    let valid_path = !path.is_empty()
        && path
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..");
    valid_host && valid_path
}

fn valid_github_asset_api(api: &str) -> bool {
    let Some(rest) = api.strip_prefix(GITHUB_API_REPOS) else {
        return false;
    };
    let mut parts = rest.split('/');
    matches!(
        (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next()
        ),
        (
            Some(owner),
            Some(repo),
            Some("releases"),
            Some("assets"),
            Some(asset_id),
            None
        ) if plain(owner) && plain(repo) && digits(asset_id)
    )
}

fn platform_fields(tool: &str, table: &Table) -> Result<Vec<String>, ReleaseError> {
    let checksum = table
        .get("checksum")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if sha256(checksum).is_none() {
        return Err(origin(tool, "checksum", checksum));
    }
    let url = table.get("url").and_then(Value::as_str).unwrap_or_default();
    if !valid_https_url(url) {
        return Err(origin(tool, "url", url));
    }
    let mut fields = vec![
        format!("checksum = \"{checksum}\""),
        format!("url = \"{url}\""),
    ];
    if let Some(value) = table.get("checksum_source") {
        let source = value.as_str().unwrap_or_default();
        if source != "mise-versions" {
            return Err(origin(tool, "checksum_source", source));
        }
        fields.push("checksum_source = \"mise-versions\"".to_owned());
    }
    if let Some(value) = table.get("url_api") {
        let api = value.as_str().unwrap_or_default();
        if !valid_github_asset_api(api) {
            return Err(origin(tool, "url_api", api));
        }
        fields.push(format!("url_api = \"{api}\""));
    }
    if let Some(value) = table.get("provenance") {
        let prov = value.as_str().unwrap_or_default();
        if !ALLOWED_PROVENANCE.contains(&prov) {
            return Err(origin(tool, "provenance", prov));
        }
        fields.push(format!("provenance = \"{prov}\""));
    }
    if let Some(value) = table.get("signer") {
        let signer = value.as_str().unwrap_or_default();
        let valid = signer
            .strip_prefix(SIGSTORE_OIDC_HTTPS)
            .is_some_and(|rest| {
                !rest.is_empty()
                    && !signer.chars().any(|ch| {
                        ch.is_control() || ch.is_whitespace() || matches!(ch, '"' | '\'' | '\\')
                    })
            });
        if !valid {
            return Err(origin(tool, "signer", signer));
        }
        fields.push(format!("signer = \"{signer}\""));
    }
    if let Some(value) = table.get("repository_ids") {
        let repo_id = value
            .as_table()
            .filter(|ids| ids.len() == 1)
            .and_then(|ids| ids.get("repository"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !digits(repo_id) {
            return Err(origin(tool, "repository_ids", repo_id));
        }
        fields.push(format!("repository_ids = {{ repository = \"{repo_id}\" }}"));
    }
    Ok(fields)
}

pub(crate) fn asset_lock_entry(
    key: &str,
    version: &str,
    lock: &Table,
    runner: &str,
) -> Result<String, ReleaseError> {
    let not_locked = || ReleaseError::BuildToolNotLocked {
        tool: key.to_owned(),
        runner: runner.to_owned(),
    };
    let platform_key = MisePlatform::runner(runner)
        .ok_or_else(not_locked)?
        .lock_key();
    let platform_name = format!("platforms.{platform_key}");
    let found = row(lock, key, version, &platform_name).ok_or_else(not_locked)?;
    let table = found
        .get(&platform_name)
        .and_then(Value::as_table)
        .ok_or_else(not_locked)?;
    let backend = found
        .get("backend")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !valid_backend(key, backend) {
        return Err(origin(key, "backend", backend));
    }
    let fields = platform_fields(key, table)?.join(", ");
    let bare = version.strip_prefix('v').unwrap_or(version);
    Ok(format!(
        "{{ version = \"{bare}\", backend = \"{backend}\", specifiers = [\"{version}\"], \"platforms.{platform_key}\" = {{ {fields} }} }}"
    ))
}

fn shell_word(word: &str) -> String {
    if word
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'/'))
    {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

pub(crate) fn resolve_asset_tools(
    assets: &[AssetPlan],
    pins: &ToolPins,
    lock: &Table,
) -> Result<BTreeMap<String, AssetBuildTools>, ReleaseError> {
    let mut asset_tools = BTreeMap::new();
    for asset in assets {
        if asset.tools.is_empty() {
            continue;
        }
        let mut resolved = Vec::with_capacity(asset.tools.len());
        let mut entries = Vec::with_capacity(asset.tools.len());
        for tool_key in &asset.tools {
            let (key, request) = single(pins, &[tool_key.as_str()], tool_key)?;
            let version = exact(request, tool_key)?;
            let entry = asset_lock_entry(key, version, lock, &asset.runs_on)?;
            resolved.push((key, format!("\"{version}\""), format!("{key}@{version}")));
            entries.push(entry);
        }
        let specs: Vec<String> = resolved.iter().map(|(_, _, spec)| spec.clone()).collect();
        let words = specs
            .iter()
            .map(|spec| shell_word(spec))
            .collect::<Vec<_>>()
            .join(" ");
        for cmd in &asset.run {
            let rendered = format!("mise --no-config --no-env --no-hooks exec {words} -- {cmd}");
            if rendered.chars().count() > MAX_ASSET_RUN_CHARACTERS {
                return Err(ReleaseError::InvalidAsset(
                    asset.name.clone(),
                    AssetProblem::RunTooLong,
                ));
            }
        }
        let keys: Vec<&str> = resolved.iter().map(|(key, _, _)| *key).collect();
        let mut config: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut lock_groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for ((key, value, _), entry) in resolved.iter().zip(&entries) {
            config.entry(key).or_default().push(value.as_str());
            lock_groups.entry(key).or_default().push(entry.as_str());
        }
        let files = render_build_files(&keys, &config, &lock_groups);
        asset_tools.insert(asset.name.clone(), AssetBuildTools { specs, files });
    }
    Ok(asset_tools)
}
