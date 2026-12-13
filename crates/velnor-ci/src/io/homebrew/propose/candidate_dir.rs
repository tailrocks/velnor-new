// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::os::fd::OwnedFd;
use std::path::{Component, Path};

use nix::dir::Dir;
use nix::errno::Errno;
use nix::fcntl::{AtFlags, OFlag, open, openat};
use nix::sys::stat::{Mode, SFlag, fstatat};
use velnor_release::homebrew::MAX_FORMULA_BYTES;

use super::super::{CASK_DIRECTORY, FORMULA_DIRECTORY};
use crate::error::CiError;
use crate::io::read_limited;

fn dir_flags() -> OFlag {
    OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC
}

fn open_no_symlink_dir(base: &Path, relative: &Path, shown: &Path) -> Result<OwnedFd, CiError> {
    if relative
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err(CiError::new(format!(
            "{} must not contain '..'",
            shown.display()
        )));
    }
    let full = if relative.is_absolute() {
        relative.to_path_buf()
    } else {
        base.join(relative)
    };
    if full
        .as_os_str()
        .to_string_lossy()
        .chars()
        .any(char::is_control)
    {
        return Err(CiError::new("candidate path contains control characters"));
    }
    let mut fd = open(Path::new("/"), dir_flags(), Mode::empty())
        .map_err(|error| CiError::new(format!("cannot read {}: {error}", shown.display())))?;
    for component in full.components() {
        if let Component::Normal(name) = component {
            fd = openat(&fd, name, dir_flags(), Mode::empty()).map_err(|error| {
                CiError::new(format!("cannot read {}: {error}", shown.display()))
            })?;
        }
    }
    Ok(fd)
}

fn read_target_subdir(
    cand_fd: &OwnedFd,
    subdir: &str,
    files: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), CiError> {
    let dir_fd = openat(cand_fd, subdir, dir_flags(), Mode::empty()).map_err(|error| {
        let reason = if error == Errno::ELOOP || error == Errno::ENOTDIR {
            format!(
                "unexpected candidate {subdir}: only {FORMULA_DIRECTORY}/<name>.rb or {CASK_DIRECTORY}/<name>.rb may be proposed"
            )
        } else {
            format!("cannot read {subdir}: {error}")
        };
        CiError::new(reason)
    })?;
    let stat_fd = openat(cand_fd, subdir, dir_flags(), Mode::empty())
        .map_err(|error| CiError::new(format!("cannot read {subdir}: {error}")))?;
    let mut dir = Dir::from_fd(dir_fd)
        .map_err(|error| CiError::new(format!("cannot list {subdir}: {error}")))?;
    for entry in dir.iter() {
        let entry =
            entry.map_err(|error| CiError::new(format!("cannot read {subdir}: {error}")))?;
        let Ok(child_name) = entry.file_name().to_str() else {
            return Err(CiError::new("candidate directory has a non-UTF-8 path"));
        };
        if child_name == "." || child_name == ".." {
            continue;
        }
        let rel = format!("{subdir}/{child_name}");
        let stat = fstatat(&stat_fd, child_name, AtFlags::AT_SYMLINK_NOFOLLOW)
            .map_err(|error| CiError::new(format!("cannot read {rel}: {error}")))?;
        if SFlag::from_bits_truncate(stat.st_mode) & SFlag::S_IFMT != SFlag::S_IFREG {
            return Err(CiError::new(format!(
                "unexpected candidate {rel}: only {subdir}/<name>.rb may be proposed"
            )));
        }
        let file_fd = openat(
            &stat_fd,
            child_name,
            OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| {
            CiError::new(format!(
                "unexpected candidate {rel}: only {subdir}/<name>.rb may be proposed"
            ))
        })?;
        let file = File::from(file_fd);
        let bytes = read_limited(file, (MAX_FORMULA_BYTES + 1) as u64)
            .map_err(|error| CiError::new(format!("cannot read {rel}: {error}")))?;
        files.push((rel, bytes));
    }
    Ok(())
}

pub(super) fn read_candidate_directory(
    requested: &Path,
    checkout: &Path,
) -> Result<Vec<(String, Vec<u8>)>, CiError> {
    let shown = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        checkout.join(requested)
    };
    let root_fd = open_no_symlink_dir(checkout, requested, &shown)?;
    let list_fd = open_no_symlink_dir(checkout, requested, &shown)?;
    let mut root_dir = Dir::from_fd(list_fd)
        .map_err(|error| CiError::new(format!("cannot list {}: {error}", shown.display())))?;
    let mut files = Vec::new();
    let mut saw_formula = false;
    let mut saw_cask = false;
    for entry in root_dir.iter() {
        let entry = entry
            .map_err(|error| CiError::new(format!("cannot read {}: {error}", shown.display())))?;
        let Ok(name) = entry.file_name().to_str() else {
            return Err(CiError::new("candidate directory has a non-UTF-8 path"));
        };
        if name == "." || name == ".." {
            continue;
        }
        if name == FORMULA_DIRECTORY {
            saw_formula = true;
        } else if name == CASK_DIRECTORY {
            saw_cask = true;
        } else {
            return Err(CiError::new(format!(
                "unexpected candidate {name}: only {FORMULA_DIR_HELP} may be proposed"
            )));
        }
        if saw_formula && saw_cask {
            return Err(CiError::new(
                "candidate directory cannot mix Formula and Casks",
            ));
        }
        read_target_subdir(&root_fd, name, &mut files)?;
    }
    Ok(files)
}

const FORMULA_DIR_HELP: &str = "Formula/<name>.rb or Casks/<name>.rb";
