// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path};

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
        .map_or_default(|name| name.to_string_lossy().into_owned());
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
    if let Some(runner_temp) = std::env::var_os("RUNNER_TEMP") {
        if path.components().any(|component| component == Component::ParentDir) {
            return Err(CiError::new(format!(
                "{} must not contain '..' when RUNNER_TEMP is set",
                path.display()
            )));
        }
        let parent = path
            .parent()
            .ok_or_else(|| CiError::new(format!("{} has no parent", path.display())))?;
        let runner_temp = Path::new(&runner_temp);
        let absolute_parent = if parent.is_absolute() {
            parent.to_path_buf()
        } else {
            std::env::current_dir()
                .map_err(|error| io_error(parent, &error))?
                .join(parent)
        };
        let absolute_runner_temp = if runner_temp.is_absolute() {
            runner_temp.to_path_buf()
        } else {
            std::env::current_dir()
                .map_err(|error| io_error(runner_temp, &error))?
                .join(runner_temp)
        };
        let canonical_parent = fs::canonicalize(&absolute_parent)
            .map_err(|error| io_error(&absolute_parent, &error))?;
        let canonical_runner_temp = fs::canonicalize(&absolute_runner_temp)
            .map_err(|error| io_error(&absolute_runner_temp, &error))?;
        if !canonical_parent.starts_with(&canonical_runner_temp)
            || !absolute_parent.starts_with(&absolute_runner_temp)
        {
            return Err(CiError::new(format!(
                "{} must be inside RUNNER_TEMP",
                path.display()
            )));
        }
        let relative_parent = absolute_parent
            .strip_prefix(&absolute_runner_temp)
            .map_err(|_| CiError::new(format!("{} must be inside RUNNER_TEMP", path.display())))?;
        let mut current = absolute_runner_temp.clone();
        if fs::symlink_metadata(&current)
            .map_err(|error| io_error(&current, &error))?
            .file_type()
            .is_symlink()
        {
            return Err(CiError::new(format!(
                "{} has a symlinked parent while RUNNER_TEMP is set",
                path.display()
            )));
        }
        for component in relative_parent.components() {
            current.push(component);
            if fs::symlink_metadata(&current)
                .map_err(|error| io_error(&current, &error))?
                .file_type()
                .is_symlink()
            {
                return Err(CiError::new(format!(
                    "{} has a symlinked parent while RUNNER_TEMP is set",
                    path.display()
                )));
            }
        }
    }
    if fs::symlink_metadata(path)
        .is_ok_and(|metadata| metadata.file_type().is_symlink())
    {
        return Err(CiError::new(format!(
            "{} must not be a symlink",
            path.display()
        )));
    }
    let name = path
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    let temporary = path.with_file_name(format!(".{name}.tmp"));
    tolerate_missing(fs::remove_file(&temporary), &temporary)?;
    write_regular(&temporary, text)?;
    fs::rename(&temporary, path).map_err(|error| io_error(path, &error))
}
