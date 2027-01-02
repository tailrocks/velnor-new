// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{copy_licenses, copy_regular, fail, package_name, relative_inside, write_stub};
use crate::error::CiError;

pub(super) fn uri_path(path: &Path) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for byte in path.to_string_lossy().bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

pub(super) fn redacted_git(text: &str) -> Option<String> {
    let rest = text.strip_prefix("git+")?;
    let (path, suffix) = match rest.split_once('#') {
        Some((path, suffix)) => (path, Some(suffix)),
        None => (rest, None),
    };
    let path = path.split('?').next().unwrap_or(path);
    let name = path
        .rsplit(['/', ':'])
        .find(|part| !part.is_empty())
        .unwrap_or("repo")
        .trim_end_matches(".git");
    Some(match suffix {
        Some(suffix) => format!("git+https://redacted.invalid/{name}#{suffix}"),
        None => format!("git+https://redacted.invalid/{name}"),
    })
}

fn path_package_id(id: &str, dest: &Path) -> Option<String> {
    let rest = id.strip_prefix("path+file://")?;
    let (_, suffix) = rest.split_once('#')?;
    Some(format!("path+file://{}#{suffix}", uri_path(dest)))
}

fn target_relative(package_root: &Path, src_path: &Path) -> PathBuf {
    if let Some(relative) = relative_inside(package_root, src_path) {
        return relative.to_path_buf();
    }
    src_path
        .file_name()
        .map_or_else(|| PathBuf::from("src/lib.rs"), PathBuf::from)
}

fn package_dest(workspace: &Path, manifest: &Path, name: &str, version: &str) -> PathBuf {
    relative_inside(workspace, manifest)
        .and_then(Path::parent)
        .map_or_else(
            || PathBuf::from("deps").join(package_name(name, version)),
            Path::to_path_buf,
        )
}

pub(super) struct PackageCopy<'a> {
    pub(super) value: &'a Value,
    pub(super) dest: PathBuf,
}

pub(super) fn copy_package<'a>(
    workspace: &Path,
    out: &Path,
    value: &'a Value,
    root_map: &mut BTreeMap<PathBuf, PathBuf>,
) -> Result<PackageCopy<'a>, CiError> {
    let name = value["name"]
        .as_str()
        .ok_or_else(|| fail("a package has no name"))?;
    let version = value["version"].as_str().unwrap_or("0.0.0");
    let manifest = PathBuf::from(
        value["manifest_path"]
            .as_str()
            .ok_or_else(|| fail("a package has no manifest path"))?,
    );
    let package_root = manifest.parent().unwrap_or(Path::new("/")).to_path_buf();
    let dest_rel = package_dest(workspace, &manifest, name, version);
    let dest = out.join(&dest_rel);
    copy_regular(&manifest, &dest.join("Cargo.toml"))?;
    copy_licenses(&package_root, &dest, value["license_file"].as_str())?;
    let targets = value["targets"]
        .as_array()
        .ok_or_else(|| fail(format!("{name} has no targets")))?;
    let mut stubs = Vec::new();
    for target in targets {
        let src = PathBuf::from(
            target["src_path"]
                .as_str()
                .ok_or_else(|| fail(format!("{name} has a target without a source")))?,
        );
        let relative = target_relative(&package_root, &src);
        stubs.push((src, relative));
    }
    let mut rewritten = Vec::new();
    for (src, relative) in stubs {
        let stub = dest.join(&relative);
        write_stub(&stub)?;
        rewritten.push((src, stub));
    }
    root_map.insert(manifest, dest.clone());
    root_map.insert(package_root, dest.clone());
    Ok(PackageCopy { value, dest })
}

pub(super) fn rewrite_package(
    copy: &PackageCopy<'_>,
    root_map: &BTreeMap<PathBuf, PathBuf>,
    ids: &mut BTreeMap<String, String>,
) -> Value {
    let mut value = copy.value.clone();
    if let Some(old_id) = value["id"].as_str()
        && let Some(new_id) = path_package_id(old_id, &copy.dest).or_else(|| redacted_git(old_id))
    {
        ids.insert(old_id.to_owned(), new_id.clone());
        value["id"] = Value::String(new_id);
    }
    if let Some(source) = value["source"].as_str()
        && let Some(redacted) = redacted_git(source)
    {
        value["source"] = Value::String(redacted);
    }
    let name = value["name"].as_str().unwrap_or("package").to_owned();
    for key in [
        "repository",
        "homepage",
        "documentation",
        "readme",
        "license_file",
    ] {
        if value.get(key).is_some_and(|item| !item.is_null()) {
            if key == "repository" || key == "homepage" || key == "documentation" {
                value[key] = Value::String(format!("https://redacted.invalid/{name}"));
            } else {
                value[key] = Value::Null;
            }
        }
    }
    value["manifest_path"] =
        Value::String(copy.dest.join("Cargo.toml").to_string_lossy().into_owned());
    let package_root = PathBuf::from(copy.value["manifest_path"].as_str().unwrap_or_default())
        .parent()
        .unwrap_or(Path::new("/"))
        .to_path_buf();
    if let Some(targets) = value["targets"].as_array_mut() {
        for target in targets {
            let src = PathBuf::from(target["src_path"].as_str().unwrap_or_default());
            let relative = target_relative(&package_root, &src);
            target["src_path"] =
                Value::String(copy.dest.join(relative).to_string_lossy().into_owned());
        }
    }
    if let Some(dependencies) = value["dependencies"].as_array_mut() {
        for dependency in dependencies {
            if let Some(source) = dependency["source"].as_str()
                && let Some(redacted) = redacted_git(source)
            {
                dependency["source"] = Value::String(redacted);
            }
            let Some(path) = dependency["path"].as_str() else {
                continue;
            };
            let candidate = PathBuf::from(path);
            if let Some(dest) = root_map.get(&candidate) {
                dependency["path"] = Value::String(dest.to_string_lossy().into_owned());
            }
        }
    }
    value
}

pub(super) fn rewrite_ids(value: &mut Value, ids: &BTreeMap<String, String>) {
    match value {
        Value::String(text) => {
            if let Some(new_id) = ids.get(text.as_str()) {
                *text = new_id.clone();
            }
        }
        Value::Array(items) => {
            for item in items {
                rewrite_ids(item, ids);
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                rewrite_ids(item, ids);
            }
        }
        _ => {}
    }
}
