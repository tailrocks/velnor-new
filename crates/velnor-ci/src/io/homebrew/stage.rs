// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use crate::error::CiError;

const FORMULA_DIRECTORY: &str = "Formula";
const FILE_MODE: u32 = 0o644;

fn io_error(path: &Path, error: &std::io::Error) -> CiError {
    CiError::new(format!("cannot use {}: {error}", path.display()))
}

fn tolerate_missing(result: std::io::Result<()>, path: &Path) -> Result<(), CiError> {
    match result {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(io_error(path, &error)),
        _ => Ok(()),
    }
}

fn write_regular(path: &Path, text: &str) -> Result<(), CiError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(FILE_MODE)
        .open(path)
        .map_err(|error| io_error(path, &error))?;
    file.write_all(text.as_bytes())
        .map_err(|error| io_error(path, &error))?;
    fs::set_permissions(path, fs::Permissions::from_mode(FILE_MODE))
        .map_err(|error| io_error(path, &error))
}

pub(super) fn stage_tap(
    taps: &Path,
    directory: &str,
    formulas: &[(String, &str)],
) -> Result<(), CiError> {
    let target = taps.join(directory);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(CiError::new(format!(
            "{} already exists, so the verified formulas cannot be staged beside it",
            target.display()
        )));
    }
    let parent = target
        .parent()
        .ok_or_else(|| CiError::new(format!("{} has no parent", target.display())))?;
    fs::create_dir_all(parent).map_err(|error| io_error(parent, &error))?;
    let leaf = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let staging = parent.join(format!(".velnor-stage-{leaf}"));
    tolerate_missing(fs::remove_dir_all(&staging), &staging)?;
    let formula_directory = staging.join(FORMULA_DIRECTORY);
    fs::create_dir_all(&formula_directory).map_err(|error| io_error(&formula_directory, &error))?;
    for (name, text) in formulas {
        write_regular(&formula_directory.join(format!("{name}.rb")), text)?;
    }
    fs::rename(&staging, &target).map_err(|error| io_error(&target, &error))
}

pub(super) fn write_record(path: &Path, text: &str) -> Result<(), CiError> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = path.with_file_name(format!(".{name}.tmp"));
    tolerate_missing(fs::remove_file(&temporary), &temporary)?;
    write_regular(&temporary, text)?;
    fs::rename(&temporary, path).map_err(|error| io_error(path, &error))
}
