// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::os::fd::OwnedFd;
use std::path::{Component, Path};

use rustix::fs::{
    AtFlags, Dir, FileType, FlockOperation, Mode, OFlags, flock, mkdirat, open, openat, renameat,
    statat, unlinkat,
};
use rustix::io::Errno;

use crate::exec::ExecError;
use crate::job_path::PinnedDir;

fn directory() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

fn walk_from(
    mut current: OwnedFd,
    base: &Path,
    relative: &Path,
    mode: Mode,
) -> Result<OwnedFd, ExecError> {
    let mut reached = base.to_path_buf();
    for component in relative.components() {
        let Component::Normal(name) = component else {
            return Err(ExecError::Invalid(format!(
                "mise policy: {} is not a plain path below {}",
                relative.display(),
                base.display()
            )));
        };
        reached.push(name);
        match mkdirat(&current, name, mode) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(error) => {
                return Err(ExecError::io(
                    format!("create {}", reached.display()),
                    error.into(),
                ));
            }
        }
        current = match openat(&current, name, directory(), Mode::empty()) {
            Ok(next) => next,
            Err(Errno::LOOP | Errno::NOTDIR) => {
                return Err(ExecError::Invalid(format!(
                    "mise policy: {} is a link or not a directory; refusing to install through it",
                    reached.display()
                )));
            }
            Err(error) => {
                return Err(ExecError::io(
                    format!("open {}", reached.display()),
                    error.into(),
                ));
            }
        };
    }
    Ok(current)
}

fn open_base(base: &Path) -> Result<OwnedFd, ExecError> {
    open(
        base,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|error| ExecError::io(format!("open {}", base.display()), error.into()))
}

pub(in crate::native::mise) async fn create_below(
    base: &Path,
    directory: &Path,
    mode: Mode,
) -> Result<OwnedFd, ExecError> {
    let relative = directory.strip_prefix(base).map_err(|_| {
        ExecError::Invalid(format!(
            "mise policy: {} is outside {}",
            directory.display(),
            base.display()
        ))
    })?;
    let (base, relative) = (base.to_path_buf(), relative.to_path_buf());
    tokio::task::spawn_blocking(move || {
        let current = open_base(&base)?;
        walk_from(current, &base, &relative, mode)
    })
    .await
    .map_err(|error| ExecError::Invalid(format!("mise install directory task: {error}")))?
}

pub(in crate::native::mise) fn create_below_at(
    base: &PinnedDir,
    shown: &Path,
    relative: &Path,
    mode: Mode,
) -> Result<OwnedFd, ExecError> {
    let current = base
        .as_fd()
        .try_clone_to_owned()
        .map_err(|error| ExecError::io(format!("open {}", shown.display()), error))?;
    walk_from(current, shown, relative, mode)
}

pub(in crate::native::mise) fn open_file(directory: &OwnedFd, name: &str) -> Option<File> {
    openat(
        directory,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()
    .map(File::from)
}

pub(in crate::native::mise) fn create_file(directory: &OwnedFd, name: &str) -> Result<File, Errno> {
    openat(
        directory,
        name,
        OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o700),
    )
    .map(File::from)
}

pub(in crate::native::mise) fn rename_within(
    directory: &OwnedFd,
    from: &str,
    to: &str,
) -> Result<(), Errno> {
    renameat(directory, from, directory, to)
}

pub(in crate::native::mise) fn remove_file(directory: &OwnedFd, name: &str) {
    let _ = unlinkat(directory, name, AtFlags::empty());
}

pub(in crate::native::mise) fn try_lock(directory: &OwnedFd) -> Result<bool, Errno> {
    match flock(directory, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(true),
        Err(Errno::WOULDBLOCK) => Ok(false),
        Err(error) => Err(error),
    }
}

pub(in crate::native::mise) fn remove_prefixed(
    directory: &OwnedFd,
    parent: &Path,
    prefix: &str,
) -> Result<(), ExecError> {
    let failed = |name: &str, errno: Errno| {
        ExecError::io(
            format!("remove stale download {}", parent.join(name).display()),
            errno.into(),
        )
    };
    let entries = Dir::read_from(directory)
        .map_err(|errno| ExecError::io(format!("read {}", parent.display()), errno.into()))?;
    for entry in entries {
        let entry = entry
            .map_err(|errno| ExecError::io(format!("read {}", parent.display()), errno.into()))?;
        let name = entry.file_name();
        if !name.to_bytes().starts_with(prefix.as_bytes()) {
            continue;
        }
        let shown = name.to_string_lossy();
        let kind = statat(directory, name, AtFlags::SYMLINK_NOFOLLOW)
            .map(|stat| FileType::from_raw_mode(stat.st_mode))
            .map_err(|errno| failed(&shown, errno))?;
        let flags = if kind == FileType::Directory {
            AtFlags::REMOVEDIR
        } else {
            AtFlags::empty()
        };
        match unlinkat(directory, name, flags) {
            Ok(()) => {}
            Err(Errno::NOTEMPTY | Errno::EXIST) => {
                return Err(ExecError::Invalid(format!(
                    "mise policy: {} is a directory that is not empty; remove it and retry",
                    parent.join(&*shown).display()
                )));
            }
            Err(errno) => return Err(failed(&shown, errno)),
        }
    }
    Ok(())
}
