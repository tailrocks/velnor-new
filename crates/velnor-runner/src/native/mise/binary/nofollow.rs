// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::fs::File;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use rustix::fs::{
    AtFlags, CWD, Dir, FileType, FlockOperation, Mode, OFlags, flock, fstat, mkdirat, open, openat,
    readlinkat, renameat, statat, unlinkat,
};
use rustix::io::Errno;

use crate::exec::ExecError;

mod escape;

fn directory() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

pub(in crate::native::mise) fn linked(path: &Path) -> ExecError {
    ExecError::Invalid(format!(
        "mise policy: {} is a link or not a directory; refusing to install through it",
        path.display()
    ))
}

pub(super) fn open_base(base: &Path) -> Result<OwnedFd, ExecError> {
    match open(base, directory(), Mode::empty()) {
        Ok(opened) => Ok(opened),
        Err(Errno::LOOP | Errno::NOTDIR) => Err(linked(base)),
        Err(error) => Err(ExecError::io(
            format!("open {}", base.display()),
            error.into(),
        )),
    }
}

fn walk(base: &Path, relative: &Path, mode: Mode) -> Result<OwnedFd, ExecError> {
    let mut current = open_base(base)?;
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
            Err(Errno::LOOP | Errno::NOTDIR) => return Err(linked(&reached)),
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
    tokio::task::spawn_blocking(move || walk(&base, &relative, mode))
        .await
        .map_err(|error| ExecError::Invalid(format!("mise install directory task: {error}")))?
}

pub(in crate::native::mise) fn make_private(path: &Path) -> Result<(), ExecError> {
    mkdirat(CWD, path, Mode::from_raw_mode(0o700))
        .map_err(|error| ExecError::io(format!("create {}", path.display()), error.into()))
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

fn same_inode(directory: &OwnedFd, name: &str, written: &rustix::fs::Stat) -> bool {
    statat(directory, name, AtFlags::SYMLINK_NOFOLLOW)
        .is_ok_and(|stat| stat.st_dev == written.st_dev && stat.st_ino == written.st_ino)
}

fn planted(name: &str) -> ExecError {
    ExecError::Invalid(format!(
        "mise policy: {name} is a link or not the verified file; refusing to install through it"
    ))
}

pub(in crate::native::mise) fn replace_file(
    directory: &OwnedFd,
    from: &str,
    to: &str,
    source: impl AsFd,
) -> Result<(), ExecError> {
    let written =
        fstat(source).map_err(|errno| ExecError::io(format!("stat {from}"), errno.into()))?;
    if !same_inode(directory, from, &written) {
        remove_file(directory, from);
        return Err(planted(to));
    }
    rename_within(directory, from, to)
        .map_err(|errno| ExecError::io(format!("install {to}"), errno.into()))?;
    if !same_inode(directory, to, &written) {
        remove_file(directory, to);
        return Err(planted(to));
    }
    Ok(())
}

pub(in crate::native::mise) fn open_file_below(
    base: &Path,
    file: &Path,
) -> Result<File, ExecError> {
    let relative = file.strip_prefix(base).map_err(|_| {
        ExecError::Invalid(format!(
            "mise policy: {} is outside {}",
            file.display(),
            base.display()
        ))
    })?;
    let mut current = open_base(base)?;
    let mut reached = base.to_path_buf();
    let mut parts = relative.components().peekable();
    while let Some(component) = parts.next() {
        let Component::Normal(name) = component else {
            return Err(ExecError::Invalid(format!(
                "mise policy: {} is not a plain path below {}",
                file.display(),
                base.display()
            )));
        };
        reached.push(name);
        let last = parts.peek().is_none();
        if last {
            return match openat(
                &current,
                name,
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            ) {
                Ok(opened) => Ok(File::from(opened)),
                Err(Errno::LOOP | Errno::NOTDIR) => Err(linked(&reached)),
                Err(error) => Err(ExecError::io(
                    format!("open {}", reached.display()),
                    error.into(),
                )),
            };
        }
        current = match openat(&current, name, directory(), Mode::empty()) {
            Ok(next) => next,
            Err(Errno::LOOP | Errno::NOTDIR) => return Err(linked(&reached)),
            Err(error) => {
                return Err(ExecError::io(
                    format!("open {}", reached.display()),
                    error.into(),
                ));
            }
        };
    }
    Err(ExecError::Invalid(format!(
        "{} has no file name",
        file.display()
    )))
}

fn scan(parent: &OwnedFd, path: &Path, roots: &[PathBuf]) -> Result<(), ExecError> {
    let entries = Dir::read_from(parent)
        .map_err(|errno| ExecError::io(format!("read {}", path.display()), errno.into()))?;
    for entry in entries {
        let entry = entry
            .map_err(|errno| ExecError::io(format!("read {}", path.display()), errno.into()))?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let child = path.join(OsStr::from_bytes(name.to_bytes()));
        let stat = statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|errno| ExecError::io(format!("stat {}", child.display()), errno.into()))?;
        let kind = FileType::from_raw_mode(stat.st_mode);
        if kind == FileType::Symlink {
            let target = readlinkat(parent, name, Vec::new()).map_err(|errno| {
                ExecError::io(format!("read {}", child.display()), errno.into())
            })?;
            escape::target_stays_inside(parent, &child, target.as_bytes(), roots)?;
            continue;
        }
        if kind != FileType::Directory {
            continue;
        }
        let opened = match openat(parent, name, directory(), Mode::empty()) {
            Ok(opened) => opened,
            Err(Errno::LOOP | Errno::NOTDIR) => return Err(linked(&child)),
            Err(error) => {
                return Err(ExecError::io(
                    format!("open {}", child.display()),
                    error.into(),
                ));
            }
        };
        scan(&opened, &child, roots)?;
    }
    Ok(())
}

pub(in crate::native::mise) async fn refuse_escaping(
    directory: &OwnedFd,
    path: &Path,
    roots: &[PathBuf],
) -> Result<(), ExecError> {
    let directory = directory
        .try_clone()
        .map_err(|source| ExecError::io(format!("duplicate {}", path.display()), source))?;
    let path = path.to_path_buf();
    let roots = roots.to_vec();
    tokio::task::spawn_blocking(move || scan(&directory, &path, &roots))
        .await
        .map_err(|error| ExecError::Invalid(format!("mise install directory task: {error}")))?
}
