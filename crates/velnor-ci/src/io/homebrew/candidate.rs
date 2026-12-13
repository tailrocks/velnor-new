// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

use crate::error::CiError;

const FORMULA_DIRECTORY: &str = "Formula";
const CASK_DIRECTORY: &str = "Casks";

#[derive(Debug)]
pub(super) struct Candidate {
    root: PathBuf,
}

fn refuse(path: &Path, reason: &str) -> CiError {
    CiError::new(format!("candidate directory {}: {reason}", path.display()))
}

fn io_error(path: &Path, error: &std::io::Error) -> CiError {
    CiError::new(format!("cannot use {}: {error}", path.display()))
}

pub(super) fn default_candidate_dir() -> Result<PathBuf, CiError> {
    Ok(fs::canonicalize(std::env::temp_dir())
        .map_err(|e| CiError::new(format!("cannot resolve the temporary directory: {e}")))?
        .join("candidate"))
}

pub(super) fn resolve(requested: Option<&Path>, checkout: &Path) -> Result<Candidate, CiError> {
    let wanted = match requested {
        Some(path) => path.to_path_buf(),
        None => default_candidate_dir()?,
    };
    let absolute = if wanted.is_absolute() {
        wanted.clone()
    } else {
        checkout.join(&wanted)
    };
    let mut existing = PathBuf::new();
    let mut missing: Vec<OsString> = Vec::new();
    for component in absolute.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => existing.push(component),
            Component::CurDir => {}
            Component::ParentDir => return Err(refuse(&wanted, "must not contain ..")),
            Component::Normal(part) => {
                if !missing.is_empty() {
                    missing.push(part.to_owned());
                    continue;
                }
                let next = existing.join(part);
                match fs::symlink_metadata(&next) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        return Err(refuse(&wanted, "has a symbolic link as a component"));
                    }
                    Ok(meta) if !meta.is_dir() => {
                        return Err(refuse(&wanted, "has a component that is not a directory"));
                    }
                    Ok(_) => existing = next,
                    Err(e) if e.kind() == ErrorKind::NotFound => missing.push(part.to_owned()),
                    Err(e) => return Err(io_error(&next, &e)),
                }
            }
        }
    }
    let mut root = fs::canonicalize(&existing).map_err(|e| io_error(&existing, &e))?;
    root.extend(&missing);
    let checkout = fs::canonicalize(checkout).map_err(|e| io_error(checkout, &e))?;
    if root.starts_with(&checkout) || checkout.starts_with(&root) {
        return Err(refuse(&wanted, "overlaps the checkout"));
    }
    if missing.is_empty() {
        let mut entries = fs::read_dir(&root).map_err(|e| io_error(&root, &e))?;
        if entries.next().is_some() {
            return Err(refuse(&wanted, "exists and is not empty"));
        }
    }
    Ok(Candidate { root })
}

impl Candidate {
    pub(super) fn write(&self, formula: &str, text: &str) -> Result<(), CiError> {
        self.write_into(FORMULA_DIRECTORY, formula, text)
    }

    pub(super) fn write_cask(&self, cask: &str, text: &str) -> Result<(), CiError> {
        self.write_into(CASK_DIRECTORY, cask, text)
    }

    fn write_into(&self, subdir: &str, name: &str, text: &str) -> Result<(), CiError> {
        let directory = self.root.join(subdir);
        fs::create_dir_all(&directory).map_err(|e| io_error(&directory, &e))?;
        let meta = fs::symlink_metadata(&directory).map_err(|e| io_error(&directory, &e))?;
        if !meta.is_dir() {
            return Err(refuse(
                &self.root,
                &format!("holds a {subdir} that is not a directory"),
            ));
        }
        let destination = directory.join(format!("{name}.rb"));
        match fs::symlink_metadata(&destination) {
            Ok(_) => return Err(refuse(&destination, "already exists")),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(&destination, &e)),
        }
        let temporary = directory.join(format!(".{name}.rb.{}.tmp", std::process::id()));
        let published = write_exclusive(&temporary, text)
            .and_then(|()| fs::hard_link(&temporary, &destination))
            .map_err(|e| io_error(&destination, &e));
        fs::remove_file(&temporary).ok();
        published
    }
}

fn write_exclusive(path: &Path, text: &str) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}
