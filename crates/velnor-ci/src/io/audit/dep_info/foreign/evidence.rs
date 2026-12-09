// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use velnor_rust::dep_info_paths;

use super::super::{modified, read};
use crate::error::CiError;
use crate::io::SOURCE_LIMIT;

const PROJECT_FILE_LIMIT: u64 = 1 << 20;

pub(super) struct Project {
    pub(super) directory: PathBuf,
    pub(super) package: Option<String>,
    pub(super) lock: Option<toml::Table>,
}

pub(super) fn dep_info(file: &Path, total: &mut u64) -> Result<(String, SystemTime), CiError> {
    let text = regular(file, total, SOURCE_LIMIT, "dep-info file")?;
    let root = dep_info_paths(&text).into_iter().next();
    let Some(root) = root.filter(|path| Path::new(path).extension().is_some_and(|ext| ext == "rs"))
    else {
        return Err(CiError::new(format!(
            "{} names no root source file, below a declared nested target directory; the audit does not credit it",
            file.display()
        )));
    };
    if Path::new(&root).is_absolute() && !std::fs::metadata(&root).is_ok_and(|m| m.is_file()) {
        return Err(CiError::new(format!(
            "{} names the root source {root}, which is not a regular file; the audit does not credit it",
            file.display()
        )));
    }
    Ok((text, modified(file)?))
}

pub(super) fn build_output(file: &Path, total: &mut u64) -> Result<String, CiError> {
    regular(file, total, SOURCE_LIMIT, "nested build-script output")
}

pub(super) fn projects(root: &Path) -> Result<Vec<Project>, CiError> {
    let listing =
        |error: std::io::Error| CiError::new(format!("cannot list {}: {error}", root.display()));
    let mut directories = vec![root.to_path_buf()];
    for entry in std::fs::read_dir(root).map_err(listing)? {
        let entry = entry.map_err(listing)?;
        if entry.file_type().map_err(listing)?.is_dir() {
            directories.push(entry.path());
        }
    }
    let mut found = Vec::new();
    for directory in directories {
        let manifest = directory.join("Cargo.toml");
        let Some(text) = optional(&manifest, "nested project manifest")? else {
            continue;
        };
        let package = parsed(&manifest, &text)?
            .get("package")
            .and_then(|package| package.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_owned);
        let lock = directory.join("Cargo.lock");
        let lock = optional(&lock, "nested project lock")?
            .map(|text| parsed(&lock, &text))
            .transpose()?;
        found.push(Project {
            directory,
            package,
            lock,
        });
    }
    Ok(found)
}

pub(super) fn canonical(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok()
}

fn parsed(file: &Path, text: &str) -> Result<toml::Table, CiError> {
    text.parse().map_err(|error| {
        CiError::new(format!(
            "{} is not valid TOML, below a declared nested target directory: {error}",
            file.display()
        ))
    })
}

fn optional(file: &Path, kind: &str) -> Result<Option<String>, CiError> {
    match std::fs::symlink_metadata(file) {
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        _ => regular(file, &mut 0, PROJECT_FILE_LIMIT, kind).map(Some),
    }
}

fn regular(file: &Path, total: &mut u64, limit: u64, kind: &str) -> Result<String, CiError> {
    if !std::fs::symlink_metadata(file).is_ok_and(|metadata| metadata.is_file()) {
        return Err(CiError::new(format!(
            "{} is absent or not a regular file, below a declared nested target directory; Cargo writes the {kind} in place, so the audit does not follow or skip it",
            file.display()
        )));
    }
    let text = read(file, total, limit, kind)?;
    if text.trim().is_empty() {
        return Err(CiError::new(format!(
            "{} is empty, below a declared nested target directory; a real {kind} is never empty, so the audit does not accept it",
            file.display()
        )));
    }
    Ok(text)
}
