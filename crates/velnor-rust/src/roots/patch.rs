// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use velnor_model::{PackageName, RepoPath, RepoView};

use crate::cargo_flags::flag_tokens;
use crate::error::{DetectError, Reason};
use crate::roots::is_cargo_config;
use crate::toml_file::table;

pub(crate) fn effective_configs(
    files: &BTreeMap<RepoPath, Vec<u8>>,
) -> impl Iterator<Item = (&RepoPath, &Vec<u8>)> {
    files.iter().filter(|(file, _)| {
        is_cargo_config(file)
            && !file
                .as_str()
                .strip_suffix(".toml")
                .and_then(|name| RepoPath::new(name).ok())
                .is_some_and(|name| files.contains_key(&name))
    })
}

pub(crate) fn patch_files<'v>(
    view: &'v RepoView,
    manifest: &RepoPath,
) -> Vec<(&'v RepoPath, &'v [u8], Option<RepoPath>)> {
    let folder = manifest.parent();
    let effective: BTreeSet<&RepoPath> = effective_configs(&view.files)
        .map(|(file, _)| file)
        .collect();
    view.files
        .iter()
        .filter_map(|(file, bytes)| {
            if file == manifest {
                return Some((file, bytes.as_slice(), folder.clone()));
            }
            if !effective.contains(file) {
                return None;
            }
            let base = file.parent().and_then(|cargo| cargo.parent());
            let applies = match (&base, &folder) {
                (None, _) => true,
                (Some(_), None) => false,
                (Some(base), Some(folder)) => {
                    folder == base || folder.as_str().starts_with(&format!("{base}/"))
                }
            };
            applies.then_some((file, bytes.as_slice(), base))
        })
        .collect()
}

pub(super) fn rustdocflags_list(bytes: &[u8], file: &RepoPath) -> Result<(), DetectError> {
    let table = table(bytes).map_err(|reason| DetectError::invalid(file, reason))?;
    let flags = table
        .get("build")
        .and_then(|build| build.get("rustdocflags"));
    let per_target = table
        .get("target")
        .and_then(toml::Value::as_table)
        .is_some_and(|targets| {
            targets
                .values()
                .any(|target| target.get("rustdocflags").is_some())
        });
    if flags.is_some_and(toml::Value::is_str) || per_target {
        return Err(DetectError::invalid(file, Reason::RustdocflagsString));
    }
    if table.contains_key("include") {
        return Err(DetectError::invalid(file, Reason::CargoConfigInclude));
    }
    let build = table.get("build").into_iter();
    let targets = table
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(|targets| targets.values());
    let caps = build
        .chain(targets)
        .flat_map(|section| [section.get("rustflags"), section.get("rustdocflags")])
        .flatten()
        .any(|flags| {
            let text = flags.to_string();
            text.contains("cap-lints")
                || text.contains("force-warn")
                || flag_tokens(flags)
                    .iter()
                    .any(|token| token.starts_with('@'))
        });
    if caps {
        return Err(DetectError::invalid(file, Reason::CapLints));
    }
    let env = table.get("env").and_then(toml::Value::as_table);
    if let Some(name) = env.into_iter().flatten().find_map(|(name, value)| {
        let forced = value
            .get("force")
            .and_then(toml::Value::as_bool)
            .unwrap_or(false);
        let checked = CHECKED_ENV.iter().any(|prefix| name.starts_with(prefix));
        (forced || checked).then(|| name.clone())
    }) {
        return Err(DetectError::invalid(file, Reason::CargoEnv(name)));
    }
    Ok(())
}

const CHECKED_ENV: &[&str] = &["CLIPPY", "RUST", "CARGO"];

pub(super) fn patches(
    bytes: &[u8],
    manifest: &RepoPath,
    base: Option<&RepoPath>,
) -> Result<Vec<(PackageName, RepoPath)>, DetectError> {
    let invalid = |key: String| DetectError::invalid(manifest, Reason::InvalidPatch(key));
    let table = table(bytes).map_err(|reason| DetectError::invalid(manifest, reason))?;
    let Some(patch) = table.get("patch") else {
        return Ok(Vec::new());
    };
    let sources = patch
        .as_table()
        .ok_or_else(|| invalid("patch".to_owned()))?;
    let mut found = Vec::new();
    for (source, entries) in sources {
        let entries = entries
            .as_table()
            .ok_or_else(|| invalid(format!("patch.{source}")))?;
        for (name, entry) in entries {
            let key = format!("patch.{source}.{name}");
            let entry = entry.as_table().ok_or_else(|| invalid(key.clone()))?;
            let Some(folder) = entry.get("path") else {
                continue;
            };
            let folder = folder.as_str().ok_or_else(|| invalid(key.clone()))?;
            if rooted(folder) {
                return Err(invalid(key));
            }
            let package = match entry.get("package") {
                Some(package) => package.as_str().ok_or_else(|| invalid(key.clone()))?,
                None => name.as_str(),
            };
            let name = PackageName::new(package).map_err(|_| invalid(key.clone()))?;
            if let Some(target) = within(base, folder) {
                found.push((name, RepoPath::new(target).map_err(|_| invalid(key))?));
            }
        }
    }
    Ok(found)
}

fn rooted(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with(['/', '\\'])
        || matches!(bytes, [drive, b':', ..] if drive.is_ascii_alphabetic())
}

pub(crate) fn within(base: Option<&RepoPath>, relative: &str) -> Option<String> {
    let mut segments = resolve(base, relative)?;
    segments.push("Cargo.toml");
    Some(segments.join("/"))
}

pub(crate) fn resolve<'a>(base: Option<&'a RepoPath>, relative: &'a str) -> Option<Vec<&'a str>> {
    if rooted(relative) {
        return None;
    }
    let mut segments: Vec<&str> =
        base.map_or_else(Vec::new, |base| base.as_str().split('/').collect());
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            other => segments.push(other),
        }
    }
    Some(segments)
}
