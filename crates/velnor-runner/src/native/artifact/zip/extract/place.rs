// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use rustix::fs::{AtFlags, FileType, Mode, mkdirat, open, openat, readlinkat, statat};
use rustix::io::Errno;

use super::{DIRECTORY, MAX_COMPONENTS, MAX_LINK_HOPS, Root};

const REFUSAL: &str = "path resolves outside the job workspace:";

pub(super) fn open_root(destination: &Path, roots: &[PathBuf]) -> Result<Root> {
    let destination = std::path::absolute(destination)
        .with_context(|| format!("resolve {}", destination.display()))?;
    let root = anchor(&destination, roots).ok_or_else(|| outside(&destination))?;
    let suffix = destination.strip_prefix(root).unwrap_or(Path::new(""));
    let handle =
        open(root, DIRECTORY, Mode::empty()).with_context(|| format!("open {}", root.display()))?;
    let handle = walk(handle, root.to_path_buf(), suffix, roots, &destination)?;
    Ok(Root {
        handle,
        path: destination,
    })
}

fn outside(path: &Path) -> anyhow::Error {
    anyhow::anyhow!("{REFUSAL} {}", path.display())
}

fn anchor<'a>(path: &Path, roots: &'a [PathBuf]) -> Option<&'a Path> {
    roots
        .iter()
        .filter(|root| path.starts_with(root))
        .max_by_key(|root| root.components().count())
        .map(PathBuf::as_path)
}

fn normalize(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                normal.pop();
            }
            Component::CurDir => {}
            other => normal.push(other),
        }
    }
    normal
}

fn names_under(path: &Path, root: &Path) -> Result<Vec<OsString>> {
    let relative = path.strip_prefix(root).map_err(|_| outside(path))?;
    let mut names = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => names.push(name.to_owned()),
            Component::CurDir => {}
            _ => return Err(outside(path)),
        }
    }
    Ok(names)
}

fn walk(
    mut current: OwnedFd,
    mut at: PathBuf,
    suffix: &Path,
    roots: &[PathBuf],
    destination: &Path,
) -> Result<OwnedFd> {
    let mut pending: VecDeque<OsString> = names_under(&at.join(suffix), &at)?.into();
    let mut hops = 0_usize;
    let mut depth = 0_usize;
    while let Some(name) = pending.pop_front() {
        depth += 1;
        if depth > MAX_COMPONENTS {
            bail!(
                "artifact entry '{}' is nested deeper than {MAX_COMPONENTS} path components",
                destination.display()
            );
        }
        let here = at.join(&name);
        let last = pending.is_empty();
        match statat(&current, &name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => {
                match mkdirat(&current, &name, Mode::from_raw_mode(0o777)) {
                    Ok(()) | Err(Errno::EXIST) => {}
                    Err(error) => {
                        return Err(error).with_context(|| format!("create {}", here.display()));
                    }
                }
                current = openat(&current, &name, DIRECTORY, Mode::empty())
                    .with_context(|| format!("open {}", here.display()))?;
                at = here;
            }
            Ok(stat) if FileType::from_raw_mode(stat.st_mode) == FileType::Symlink && last => {
                return Err(outside(&here));
            }
            Ok(stat) if FileType::from_raw_mode(stat.st_mode) == FileType::Symlink => {
                let target = readlinkat(&current, &name, Vec::new())
                    .with_context(|| format!("read {}", here.display()))?;
                hops += 1;
                if hops > MAX_LINK_HOPS {
                    bail!(
                        "artifact entry '{}' leads through too many symbolic links",
                        destination.display()
                    );
                }
                let linked = normalize(&join_link(&at, OsStr::from_bytes(target.to_bytes())));
                let root = anchor(&linked, roots).ok_or_else(|| outside(&here))?;
                let mut rest = names_under(&linked, root)?;
                rest.extend(pending.drain(..));
                pending.extend(rest);
                current = open(root, DIRECTORY, Mode::empty())
                    .with_context(|| format!("open {}", root.display()))?;
                at = root.to_path_buf();
            }
            Ok(_) => {
                current = openat(&current, &name, DIRECTORY, Mode::empty())
                    .with_context(|| format!("open {}", here.display()))?;
                at = here;
            }
            Err(error) => return Err(error).with_context(|| format!("open {}", here.display())),
        }
    }
    Ok(current)
}

fn join_link(directory: &Path, target: &OsStr) -> PathBuf {
    let target = Path::new(OsStr::from_bytes(target.as_bytes()));
    if target.is_absolute() {
        target.to_path_buf()
    } else {
        directory.join(target)
    }
}
