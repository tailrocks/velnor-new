// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use serde_json::{Map, Value};

mod manifest;
mod package;
mod relocate;

pub(crate) use relocate::relocate;

use crate::error::CiError;

use self::package::{copy_package, rewrite_ids, rewrite_package};
use crate::handoff::STUB_BYTES;

const LICENSE_PREFIXES: [&str; 4] = ["LICENSE", "LICENCE", "COPYING", "NOTICE"];

fn fail(what: impl std::fmt::Display) -> CiError {
    CiError::new(format!("cannot build the reduced policy closure: {what}"))
}

fn package_name(name: &str, version: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let version: String = version
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{clean}-{version}")
}

fn relative_inside<'a>(base: &Path, path: &'a Path) -> Option<&'a Path> {
    path.strip_prefix(base).ok().filter(|rel| {
        !rel.components()
            .any(|part| matches!(part, Component::ParentDir | Component::RootDir))
    })
}

fn copy_regular(from: &Path, to: &Path) -> Result<(), CiError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| fail(format!("create {}: {e}", parent.display())))?;
    }
    let meta =
        fs::symlink_metadata(from).map_err(|e| fail(format!("stat {}: {e}", from.display())))?;
    if !meta.is_file() {
        return Err(fail(format!("{} is not a regular file", from.display())));
    }
    let mut source = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(from)
        .map_err(|e| fail(format!("open {}: {e}", from.display())))?;
    let opened = source
        .metadata()
        .map_err(|e| fail(format!("stat {}: {e}", from.display())))?;
    if !opened.is_file() {
        return Err(fail(format!("{} is not a regular file", from.display())));
    }
    let mut dest =
        fs::File::create(to).map_err(|e| fail(format!("create {}: {e}", to.display())))?;
    io::copy(&mut source, &mut dest).map_err(|e| fail(format!("copy {}: {e}", from.display())))?;
    dest.flush()
        .map_err(|e| fail(format!("write {}: {e}", to.display())))?;
    Ok(())
}

fn copy_regular_bytes(bytes: &str, to: &Path) -> Result<(), CiError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| fail(format!("create {}: {e}", parent.display())))?;
    }
    fs::write(to, bytes).map_err(|e| fail(format!("write {}: {e}", to.display())))
}

fn write_stub(path: &Path) -> Result<(), CiError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| fail(format!("create {}: {e}", parent.display())))?;
    }
    fs::write(path, STUB_BYTES).map_err(|e| fail(format!("write {}: {e}", path.display())))
}

fn safe_relative(relative: &str) -> Option<&Path> {
    let path = Path::new(relative);
    if path.is_absolute()
        || path
            .components()
            .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    Some(path)
}

fn copy_licenses(package_root: &Path, dest: &Path, declared: Option<&str>) -> Result<(), CiError> {
    if let Some(relative) = declared {
        let Some(relative) = safe_relative(relative) else {
            return Err(fail(format!(
                "license-file {relative} must stay inside its package"
            )));
        };
        let from = package_root.join(relative);
        match fs::symlink_metadata(&from) {
            Ok(meta) if meta.is_file() => {
                let root = fs::canonicalize(package_root)
                    .map_err(|e| fail(format!("resolve {}: {e}", package_root.display())))?;
                let real = fs::canonicalize(&from)
                    .map_err(|e| fail(format!("resolve {}: {e}", from.display())))?;
                if !real.starts_with(&root) {
                    return Err(fail(format!(
                        "license-file {} must stay inside its package",
                        relative.display()
                    )));
                }
                copy_regular(&from, &dest.join(relative))?;
            }
            Ok(_) => {
                return Err(fail(format!(
                    "license-file {} must be a regular file inside its package",
                    relative.display()
                )));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(fail(format!(
                    "inspect license-file {}: {error}",
                    relative.display()
                )));
            }
        }
    }
    let Ok(entries) = fs::read_dir(package_root) else {
        return Ok(());
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let upper = name.to_ascii_uppercase();
        if !LICENSE_PREFIXES
            .iter()
            .any(|prefix| upper.starts_with(prefix))
        {
            continue;
        }
        let from = entry.path();
        if fs::symlink_metadata(&from).is_ok_and(|meta| meta.is_file()) {
            copy_regular(&from, &dest.join(&name))?;
        }
    }
    Ok(())
}

fn metadata(workspace: &Path) -> Result<Value, CiError> {
    let output = Command::new("cargo")
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--format-version",
            "1",
            "--config",
            "build.rustc-wrapper=\"\"",
            "--config",
            "build.rustc-workspace-wrapper=\"\"",
            "--config",
            "env.RUSTC=\"rustc\"",
            "--config",
            "env.RUSTDOC=\"rustdoc\"",
            "--config",
            "env.RUSTC_WRAPPER=\"\"",
            "--config",
            "env.RUSTC_WORKSPACE_WRAPPER=\"\"",
        ])
        .current_dir(workspace)
        .env("RUSTC", "rustc")
        .env("RUSTDOC", "rustdoc")
        .env("RUSTC_WRAPPER", "")
        .env("RUSTC_WORKSPACE_WRAPPER", "")
        .env("CARGO_BUILD_RUSTC_WRAPPER", "")
        .env("CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER", "")
        .output()
        .map_err(|e| fail(format!("run cargo metadata: {e}")))?;
    if !output.status.success() {
        return Err(fail(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    serde_json::from_slice(&output.stdout).map_err(|e| fail(format!("cargo metadata JSON: {e}")))
}

pub(crate) fn build(workspace: &Path, out: &Path) -> Result<(), CiError> {
    let workspace =
        fs::canonicalize(workspace).map_err(|e| fail(format!("resolve workspace: {e}")))?;
    let full = metadata(&workspace)?;
    let workspace_root = PathBuf::from(
        full["workspace_root"]
            .as_str()
            .ok_or_else(|| fail("cargo metadata has no workspace_root"))?,
    );
    fs::create_dir_all(out).map_err(|e| fail(format!("create {}: {e}", out.display())))?;
    let packages = full["packages"]
        .as_array()
        .ok_or_else(|| fail("cargo metadata has no packages"))?;
    let mut root_map = BTreeMap::new();
    let mut copies = Vec::new();
    for package in packages {
        copies.push(copy_package(&workspace_root, out, package, &mut root_map)?);
    }
    let mut canonical_map = root_map.clone();
    let mut git_map = BTreeMap::new();
    for copy in &copies {
        let manifest = PathBuf::from(copy.value["manifest_path"].as_str().unwrap_or_default());
        for path in [
            manifest.clone(),
            manifest.parent().unwrap_or(Path::new("/")).to_path_buf(),
        ] {
            if let Ok(real) = fs::canonicalize(&path) {
                canonical_map.insert(real, copy.dest.clone());
            }
        }
        if let Some(source) = copy.value["source"].as_str()
            && source.starts_with("git+")
        {
            git_map.insert(manifest::normalize_git(source), copy.dest.clone());
        }
    }
    let rewrite = manifest::Rewrite::new(&canonical_map, &git_map, out);
    for copy in &copies {
        let manifest = PathBuf::from(copy.value["manifest_path"].as_str().unwrap_or_default());
        let body = rewrite.manifest(&manifest, &copy.dest)?;
        copy_regular_bytes(&body, &copy.dest.join("Cargo.toml"))?;
    }
    let root_manifest = workspace_root.join("Cargo.toml");
    if root_manifest.is_file() {
        let body = rewrite.manifest(&root_manifest, out)?;
        copy_regular_bytes(&body, &out.join("Cargo.toml"))?;
    }
    let lock = workspace_root.join("Cargo.lock");
    if lock.is_file() {
        let text =
            fs::read_to_string(&lock).map_err(|e| fail(format!("read {}: {e}", lock.display())))?;
        let body = manifest::Rewrite::lockfile(&text)?;
        copy_regular_bytes(&body, &out.join("Cargo.lock"))?;
    }
    let mut rewritten = Vec::new();
    let mut ids = BTreeMap::new();
    for copy in &copies {
        rewritten.push(rewrite_package(copy, &root_map, &mut ids));
    }
    let mut meta = full.as_object().cloned().unwrap_or_else(Map::new);
    meta.insert("packages".to_owned(), Value::Array(rewritten));
    for key in ["workspace_members", "workspace_default_members", "resolve"] {
        if let Some(value) = meta.get_mut(key) {
            rewrite_ids(value, &ids);
        }
    }
    meta.insert(
        "workspace_root".to_owned(),
        Value::String(out.to_string_lossy().into_owned()),
    );
    let target = Value::String(out.join("target").to_string_lossy().into_owned());
    for key in ["target_directory", "build_directory"] {
        if meta.contains_key(key) {
            meta.insert(key.to_owned(), target.clone());
        }
    }
    let body = serde_json::to_vec(&Value::Object(meta))
        .map_err(|e| fail(format!("metadata JSON: {e}")))?;
    let path = out.join("metadata.json");
    fs::write(&path, body)
        .map_err(|e| io::Error::other(format!("write {}: {e}", path.display())))
        .map_err(fail)?;
    Ok(())
}
