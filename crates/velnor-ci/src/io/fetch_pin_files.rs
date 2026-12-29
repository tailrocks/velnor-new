// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

use crate::error::CiError;

pub(super) struct Checkout {
    root: PathBuf,
}

impl Checkout {
    pub(super) fn current() -> Result<Self, CiError> {
        std::env::current_dir()
            .and_then(std::fs::canonicalize)
            .map(|root| Self { root })
            .map_err(|error| CiError::new(format!("cannot resolve the checkout: {error}")))
    }

    pub(super) fn relative(&self, path: &Path) -> Result<PathBuf, CiError> {
        let outside = || {
            CiError::new(format!(
                "{} is outside the checkout, so its git pins cannot be checked",
                path.display()
            ))
        };
        let inside = if path.is_absolute() {
            path.strip_prefix(&self.root).map_err(|_| outside())?
        } else {
            path
        };
        inside
            .components()
            .filter(|component| *component != Component::CurDir)
            .map(|component| match component {
                Component::Normal(name) => Ok(name),
                _ => Err(outside()),
            })
            .collect()
    }

    pub(super) fn read(&self, relative: &Path, limit: u64) -> Result<Option<String>, CiError> {
        let unreadable = |reason: &dyn std::fmt::Display| {
            CiError::new(format!("cannot read {}: {reason}", relative.display()))
        };
        let mut path = self.root.clone();
        for component in relative.components() {
            path.push(component);
            match std::fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.is_symlink() => {
                    return Err(unreadable(&"a symbolic link is on its path"));
                }
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(unreadable(&error)),
            }
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
            .map_err(|error| unreadable(&error))?;
        if !file.metadata().map_err(|e| unreadable(&e))?.is_file() {
            return Err(unreadable(&"not a regular file"));
        }
        let bytes = super::read_limited(file, limit)
            .map_err(|_| unreadable(&format!("larger than {limit} bytes")))?;
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| unreadable(&"not UTF-8"))
    }
}
