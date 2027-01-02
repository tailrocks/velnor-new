// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rustix::fs::Stat;

use super::fsutil::dev_ino;
use crate::error::CowError;

pub(super) fn ensure_outside(src_stat: &Stat, src: &Path, dst: &Path) -> Result<(), CowError> {
    let target = dev_ino(src_stat);
    let absolute = if dst.is_absolute() {
        dst.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| CowError::io(dst, error))?
            .join(dst)
    };
    let mut current = resolved_existing(&absolute).map_err(|error| CowError::io(dst, error))?;
    loop {
        let meta = std::fs::metadata(&current).map_err(|error| CowError::io(dst, error))?;
        if (meta.dev(), meta.ino()) == target {
            return Err(CowError::DestinationInsideSource {
                src: src.to_path_buf(),
                dst: dst.to_path_buf(),
            });
        }
        let Some(parent) = current.parent() else {
            return Ok(());
        };
        current = parent.to_path_buf();
    }
}

fn resolved_existing(path: &Path) -> io::Result<PathBuf> {
    let mut probe = path.to_path_buf();
    loop {
        match std::fs::canonicalize(&probe) {
            Ok(canonical) => return Ok(canonical),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if !probe.pop() {
                    return Err(error);
                }
            }
            Err(error) => return Err(error),
        }
    }
}
