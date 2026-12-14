// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nix::errno::Errno;
use nix::fcntl::{AtFlags, OFlag, open, openat, renameat};
use nix::sys::stat::{Mode, SFlag, fstatat};
use nix::unistd::{UnlinkatFlags, unlinkat};

use crate::error::CiError;

const FORMULA_DIRECTORY: &str = "Formula";
const CASK_DIRECTORY: &str = "Casks";
const FILE_MODE: u32 = 0o644;
static NEXT_RECORD_TEMP: AtomicU64 = AtomicU64::new(0);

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
    casks: &[(String, &str)],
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
    fs::create_dir_all(&staging).map_err(|error| io_error(&staging, &error))?;
    if !formulas.is_empty() {
        let formula_directory = staging.join(FORMULA_DIRECTORY);
        fs::create_dir_all(&formula_directory)
            .map_err(|error| io_error(&formula_directory, &error))?;
        for (name, text) in formulas {
            write_regular(&formula_directory.join(format!("{name}.rb")), text)?;
        }
    }
    if !casks.is_empty() {
        let cask_directory = staging.join(CASK_DIRECTORY);
        fs::create_dir_all(&cask_directory).map_err(|error| io_error(&cask_directory, &error))?;
        for (name, text) in casks {
            write_regular(&cask_directory.join(format!("{name}.rb")), text)?;
        }
    }
    fs::rename(&staging, &target).map_err(|error| io_error(&target, &error))
}

pub(super) fn write_record(path: &Path, text: &str) -> Result<(), CiError> {
    let runner_temp = std::env::var_os("RUNNER_TEMP")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| CiError::new("set RUNNER_TEMP before writing the detect record"))?;
    if !runner_temp.is_absolute() || has_parent_component(&runner_temp) {
        return Err(CiError::new(
            "RUNNER_TEMP must be an absolute path without '..'",
        ));
    }
    if has_parent_component(path) {
        return Err(CiError::new(format!(
            "{} must not contain '..'",
            path.display()
        )));
    }
    let absolute_path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| io_error(path, &error))?
            .join(path)
    };
    let relative_path = absolute_path
        .strip_prefix(&runner_temp)
        .map_err(|_| CiError::new(format!("{} must be inside RUNNER_TEMP", path.display())))?;
    let name = relative_path
        .file_name()
        .ok_or_else(|| CiError::new(format!("{} has no file name", path.display())))?;
    let relative_parent = relative_path.parent().unwrap_or_else(|| Path::new(""));
    let runner_directory = open_directory(&runner_temp, path)?;
    let parent = descend(runner_directory, relative_parent, path)?;
    write_record_at(&parent, name, path, text)
}

fn has_parent_component(path: &Path) -> bool {
    path.components()
        .any(|component| component == Component::ParentDir)
}

fn directory_flags() -> OFlag {
    OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC
}

fn open_directory(path: &Path, shown: &Path) -> Result<std::os::fd::OwnedFd, CiError> {
    let mut directory = open(Path::new("/"), directory_flags(), Mode::empty())
        .map_err(|error| errno_error(shown, error))?;
    for component in path.components() {
        if let Component::Normal(name) = component {
            directory = openat(&directory, name, directory_flags(), Mode::empty())
                .map_err(|error| errno_error(shown, error))?;
        }
    }
    Ok(directory)
}

fn descend(
    mut directory: std::os::fd::OwnedFd,
    relative: &Path,
    shown: &Path,
) -> Result<std::os::fd::OwnedFd, CiError> {
    for component in relative.components() {
        let Component::Normal(name) = component else {
            return Err(CiError::new(format!(
                "{} must be inside RUNNER_TEMP",
                shown.display()
            )));
        };
        directory = openat(&directory, name, directory_flags(), Mode::empty())
            .map_err(|error| errno_error(shown, error))?;
    }
    Ok(directory)
}

fn write_record_at(
    parent: &std::os::fd::OwnedFd,
    name: &OsStr,
    shown: &Path,
    text: &str,
) -> Result<(), CiError> {
    match fstatat(parent, name, AtFlags::AT_SYMLINK_NOFOLLOW) {
        Ok(stat) if SFlag::from_bits_truncate(stat.st_mode) & SFlag::S_IFMT == SFlag::S_IFLNK => {
            return Err(CiError::new(format!(
                "{} must not be a symlink",
                shown.display()
            )));
        }
        Ok(_) | Err(Errno::ENOENT) => {}
        Err(error) => return Err(errno_error(shown, error)),
    }
    let (temporary, descriptor) = loop {
        let mut candidate = OsString::from(".");
        candidate.push(name);
        candidate.push(format!(
            ".tmp-{}-{}",
            std::process::id(),
            NEXT_RECORD_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        match openat(
            parent,
            candidate.as_os_str(),
            OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
            Mode::empty(),
        ) {
            Ok(descriptor) => break (candidate, descriptor),
            Err(Errno::EEXIST) => {}
            Err(error) => return Err(errno_error(shown, error)),
        }
    };
    let mut file = File::from(descriptor);
    let result = file
        .write_all(text.as_bytes())
        .map_err(|error| io_error(shown, &error))
        .and_then(|()| {
            file.set_permissions(fs::Permissions::from_mode(FILE_MODE))
                .map_err(|error| io_error(shown, &error))
        })
        .and_then(|()| {
            renameat(parent, temporary.as_os_str(), parent, name)
                .map_err(|error| errno_error(shown, error))
        });
    if result.is_err() {
        unlinkat(parent, temporary.as_os_str(), UnlinkatFlags::NoRemoveDir).unwrap_or(());
    }
    result
}

fn errno_error(path: &Path, error: Errno) -> CiError {
    io_error(path, &std::io::Error::from(error))
}
