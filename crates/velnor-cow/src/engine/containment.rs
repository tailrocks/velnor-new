// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rustix::fs::Stat;

use super::fsutil::dev_ino;
use crate::error::CowError;

const MAX_SYMLINK_HOPS: usize = 40;

pub(super) struct Resolved {
    pub(super) path: PathBuf,
    pub(super) check: Option<PathBuf>,
}

pub(super) fn inside_source(src: &Path, dst: &Path) -> CowError {
    CowError::DestinationInsideSource {
        src: src.to_path_buf(),
        dst: dst.to_path_buf(),
    }
}

pub(super) fn ensure_outside(
    src_stat: &Stat,
    src: &Path,
    dst: &Path,
    target: &Path,
) -> Result<(), CowError> {
    let wanted = dev_ino(src_stat);
    let absolute = if target.is_absolute() {
        target.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| CowError::io(dst, error))?
            .join(target)
    };
    let mut current = resolved_existing(&absolute).map_err(|error| CowError::io(dst, error))?;
    loop {
        let meta = std::fs::metadata(&current).map_err(|error| CowError::io(dst, error))?;
        if (meta.dev(), meta.ino()) == wanted {
            return Err(inside_source(src, dst));
        }
        let Some(parent) = current.parent() else {
            return Ok(());
        };
        current = parent.to_path_buf();
    }
}

pub(super) fn resolve_destination(dst: &Path) -> Result<Resolved, CowError> {
    let bytes = dst.as_os_str().as_bytes();
    let mut end = bytes.len();
    while end > 1 && bytes[end - 1] == b'/' {
        end -= 1;
    }
    let trimmed = PathBuf::from(OsStr::from_bytes(&bytes[..end]));
    let trimmed_bytes = trimmed.as_os_str().as_bytes();
    if ends_with_dot_component(trimmed_bytes) {
        let base_bytes = &trimmed_bytes[..trimmed_bytes.len() - 2];
        let base = if base_bytes.is_empty() {
            Path::new("/")
        } else {
            Path::new(OsStr::from_bytes(base_bytes))
        };
        return match std::fs::symlink_metadata(base) {
            Ok(_) => Err(CowError::DestinationExists {
                path: dst.to_path_buf(),
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(CowError::io(
                dst,
                io::Error::from_raw_os_error(rustix::io::Errno::NOENT.raw_os_error()),
            )),
            Err(error) => Err(CowError::io(dst, error)),
        };
    }
    if end == bytes.len() {
        return Ok(Resolved {
            path: dst.to_path_buf(),
            check: None,
        });
    }
    match std::fs::symlink_metadata(&trimmed) {
        Ok(meta) if meta.file_type().is_symlink() => {
            let resolved = follow_symlinks(&trimmed).map_err(|error| CowError::io(dst, error))?;
            Ok(Resolved {
                path: trimmed,
                check: Some(resolved),
            })
        }
        _ => Ok(Resolved {
            path: trimmed,
            check: None,
        }),
    }
}

fn ends_with_dot_component(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes.last() == Some(&b'.') && bytes[bytes.len() - 2] == b'/'
}

fn follow_symlinks(path: &Path) -> io::Result<PathBuf> {
    let mut current = path.to_path_buf();
    for _ in 0..=MAX_SYMLINK_HOPS {
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let target = std::fs::read_link(&current)?;
                let base = if target.is_absolute() {
                    PathBuf::new()
                } else {
                    current
                        .parent()
                        .unwrap_or_else(|| Path::new(""))
                        .to_path_buf()
                };
                current = trim_trailing_separators(base.join(target));
            }
            Ok(_) => return Ok(current),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(current),
            Err(error) => return Err(error),
        }
    }
    Err(rustix::io::Errno::LOOP.into())
}

fn trim_trailing_separators(path: PathBuf) -> PathBuf {
    let bytes = path.as_os_str().as_bytes();
    let mut end = bytes.len();
    while end > 1 && bytes[end - 1] == b'/' {
        end -= 1;
    }
    if end == bytes.len() {
        path
    } else {
        PathBuf::from(OsStr::from_bytes(&bytes[..end]))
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
