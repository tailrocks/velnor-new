// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use crate::error::CiError;
use crate::release::CargoPathEntry;

const CONFIG_ENTRIES: &[(&str, bool)] = &[
    (".cargo", false),
    (".cargo/config", true),
    (".cargo/config.toml", true),
];

const SKIPPED_DIRECTORIES: &[&str] = &[".git", ".cargo"];

pub(super) fn discovery(top: &Path, file: &Path) -> Result<Vec<CargoPathEntry>, CiError> {
    let relative = file.strip_prefix(top).unwrap_or(file);
    let root = relative.parent().unwrap_or_else(|| Path::new(""));
    if root.is_absolute() || root.components().any(|part| part == Component::ParentDir) {
        return Err(CiError::new(format!(
            "{} is not inside the checkout",
            file.display()
        )));
    }
    let mut entries = Vec::new();
    for directory in root.ancestors() {
        let here = top.join(directory);
        if !directory.as_os_str().is_empty() {
            entries.extend(entry(directory, &here, false)?);
        }
        config_entries(directory, &here, &mut entries)?;
    }
    let mut seen: BTreeSet<String> = entries.iter().map(|found| found.path.clone()).collect();
    for directory in checkout_directories(top)? {
        let mut found = Vec::new();
        config_entries(&directory, &top.join(&directory), &mut found)?;
        entries.extend(
            found
                .into_iter()
                .filter(|new| seen.insert(new.path.clone())),
        );
    }
    Ok(entries)
}

fn config_entries(
    shown: &Path,
    real: &Path,
    entries: &mut Vec<CargoPathEntry>,
) -> Result<(), CiError> {
    for &(name, with_text) in CONFIG_ENTRIES {
        entries.extend(entry(&shown.join(name), &real.join(name), with_text)?);
    }
    Ok(())
}

fn checkout_directories(top: &Path) -> Result<Vec<PathBuf>, CiError> {
    let mut found = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(directory) = pending.pop() {
        let listing = fs::read_dir(top.join(&directory))
            .map_err(|e| CiError::new(format!("cannot inspect {}: {e}", directory.display())))?;
        let mut children = Vec::new();
        for child in listing {
            let child = child.map_err(|e| {
                CiError::new(format!("cannot inspect {}: {e}", directory.display()))
            })?;
            let name = child.file_name();
            let real_directory = child.file_type().is_ok_and(|kind| kind.is_dir());
            if real_directory && !SKIPPED_DIRECTORIES.iter().any(|skip| name == *skip) {
                children.push(directory.join(name));
            }
        }
        children.sort();
        pending.extend(children);
        found.push(directory);
    }
    Ok(found)
}

fn entry(shown: &Path, real: &Path, with_text: bool) -> Result<Option<CargoPathEntry>, CiError> {
    let fail = |e: std::io::Error| CiError::new(format!("cannot inspect {}: {e}", shown.display()));
    let meta = match fs::symlink_metadata(real) {
        Ok(meta) => meta,
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(None);
        }
        Err(error) => return Err(fail(error)),
    };
    let symlink = meta.file_type().is_symlink();
    let text = if with_text && meta.is_file() {
        Some(fs::read_to_string(real).map_err(fail)?)
    } else {
        None
    };
    Ok((symlink || text.is_some()).then(|| CargoPathEntry {
        path: shown.display().to_string(),
        symlink,
        text,
    }))
}
