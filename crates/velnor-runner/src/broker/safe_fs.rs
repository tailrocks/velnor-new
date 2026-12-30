// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

use anyhow::{Context, Result};
use rustix::fs::{
    AtFlags, CWD, Dir, FileType, Mode, OFlags, RawMode, chmodat, fchmod, fstat, mkdirat, openat,
    renameat, unlinkat,
};
use rustix::io::Errno;
use rustix::path::Arg;

use super::purge_seam;

const OPEN_LEVELS: usize = 32;

#[cfg(target_os = "linux")]
const HANDLE: OFlags = OFlags::PATH;
#[cfg(target_os = "macos")]
const HANDLE: OFlags = OFlags::from_bits_retain(libc::O_SEARCH as u32);
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
const HANDLE: OFlags = OFlags::RDONLY;

pub(crate) const SEARCH_DIRECTORY: OFlags = HANDLE
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

pub(crate) fn search_path(path: &Path) -> rustix::io::Result<OwnedFd> {
    openat(
        CWD,
        path,
        HANDLE | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
}

pub(crate) fn uninterrupted<T>(
    mut call: impl FnMut() -> rustix::io::Result<T>,
) -> rustix::io::Result<T> {
    loop {
        match call() {
            Err(Errno::INTR) => {}
            done => return done,
        }
    }
}

pub(crate) fn directory_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

pub(crate) fn open_path(path: &Path) -> rustix::io::Result<OwnedFd> {
    openat(
        CWD,
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
}

pub(crate) fn enter_directory_as(
    parent: BorrowedFd<'_>,
    name: &OsStr,
    bits: RawMode,
) -> rustix::io::Result<(OwnedFd, bool)> {
    match openat(parent, name, directory_flags(), Mode::empty()) {
        Err(Errno::NOENT) => {
            let created = match mkdirat(parent, name, Mode::from_bits_truncate(bits)) {
                Ok(()) => true,
                Err(Errno::EXIST) => false,
                Err(error) => return Err(error),
            };
            Ok((
                openat(parent, name, directory_flags(), Mode::empty())?,
                created,
            ))
        }
        other => other.map(|directory| (directory, false)),
    }
}

pub(crate) fn enter_directory(parent: BorrowedFd<'_>, name: &OsStr) -> rustix::io::Result<OwnedFd> {
    enter_directory_as(parent, name, 0o777).map(|(directory, _)| directory)
}

pub(crate) fn is_regular_mode(mode: RawMode) -> bool {
    FileType::from_raw_mode(mode) == FileType::RegularFile
}

pub(crate) fn open_regular<P: Arg>(parent: BorrowedFd<'_>, path: P) -> io::Result<File> {
    let fd = openat(
        parent,
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let kind = fstat(&fd)?;
    if is_regular_mode(kind.st_mode) {
        Ok(File::from(fd))
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ))
    }
}

fn grant_owner(directory: &OwnedFd) -> rustix::io::Result<()> {
    let mode = fstat(directory)?.st_mode;
    fchmod(directory, Mode::from_bits_truncate(mode | 0o700))
}

pub(crate) fn remove_entry(
    from: BorrowedFd<'_>,
    name: &OsStr,
    aside: BorrowedFd<'_>,
) -> Result<()> {
    if let Ok(entry) = openat(from, name, directory_flags(), Mode::empty()) {
        grant_owner(&entry).context("make the cache entry movable")?;
    }
    let target = uuid::Uuid::new_v4().to_string();
    match renameat(from, name, aside, target.as_str()) {
        Ok(()) => purge(aside, OsStr::new(&target))
            .context("the entry left its scope but could not be purged"),
        Err(Errno::NOENT) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

struct Level {
    fd: OwnedFd,
    name: OsString,
    children: Vec<OsString>,
    retries: usize,
}

enum Step {
    Gone,
    Level(Level),
    Hoisted(OsString),
}

const PURGE_RETRY_LIMIT: usize = 1024;

pub(crate) fn names(fd: &OwnedFd) -> Result<Vec<OsString>, Errno> {
    let mut out = Vec::new();
    for item in Dir::read_from(fd)? {
        let name = OsStr::from_bytes(item?.file_name().to_bytes()).to_owned();
        if name != "." && name != ".." {
            out.push(name);
        }
    }
    Ok(out)
}

fn grant_entry(parent: BorrowedFd<'_>, name: &OsStr) -> rustix::io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        let entry = openat(
            parent,
            name,
            OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        let path = PathBuf::from(format!("/proc/self/fd/{}", entry.as_raw_fd()));
        chmodat(CWD, path, Mode::from_raw_mode(0o700), AtFlags::empty())
    }
    #[cfg(target_os = "macos")]
    {
        chmodat(
            parent,
            name,
            Mode::from_raw_mode(0o700),
            AtFlags::SYMLINK_NOFOLLOW,
        )
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (parent, name);
        Err(Errno::ACCESS)
    }
}

fn open_level(parent: BorrowedFd<'_>, name: &OsStr) -> rustix::io::Result<OwnedFd> {
    let flags = directory_flags();
    match openat(parent, name, flags, Mode::empty()) {
        Err(Errno::ACCESS | Errno::PERM) => {
            grant_entry(parent, name)?;
            openat(parent, name, flags, Mode::empty())
        }
        other => other,
    }
}

fn descend(parent: BorrowedFd<'_>, name: &OsStr, root: BorrowedFd<'_>, deep: bool) -> Result<Step> {
    match open_level(parent, name) {
        Ok(_) if deep => {
            purge_seam::pause_rename();
            let hoisted = OsString::from(format!(".purge-{}", uuid::Uuid::new_v4()));
            match renameat(parent, name, root, hoisted.as_os_str()) {
                Ok(()) => {
                    purge_seam::pause_hoist();
                    Ok(Step::Hoisted(hoisted))
                }
                Err(Errno::NOENT) => Ok(Step::Gone),
                Err(error) => {
                    if matches!(open_level(parent, name), Err(Errno::NOENT)) {
                        Ok(Step::Gone)
                    } else {
                        Err(error.into())
                    }
                }
            }
        }
        Ok(fd) => {
            let _ = grant_owner(&fd);
            let children = names(&fd)?;
            Ok(Step::Level(Level {
                fd,
                name: name.to_owned(),
                children,
                retries: 0,
            }))
        }
        Err(Errno::NOENT) => Ok(Step::Gone),
        Err(Errno::LOOP | Errno::NOTDIR) => {
            match unlinkat(parent, name, AtFlags::empty()) {
                Ok(()) | Err(Errno::NOENT) => {}
                Err(error) => return Err(error.into()),
            }
            Ok(Step::Gone)
        }
        Err(error) => Err(error.into()),
    }
}

fn purge_one(root: BorrowedFd<'_>, name: &OsStr, pending: &mut Vec<OsString>) -> Result<()> {
    let mut stack = Vec::new();
    match descend(root, name, root, false)? {
        Step::Level(level) => {
            purge_seam::pause_purge(name);
            stack.push(level);
        }
        Step::Gone | Step::Hoisted(_) => return Ok(()),
    }
    while let Some(top) = stack.len().checked_sub(1) {
        let Some(child) = stack[top].children.pop() else {
            if let Some(mut done) = stack.pop() {
                let parent = stack.last().map_or(root, |level| level.fd.as_fd());
                match unlinkat(parent, &done.name, AtFlags::REMOVEDIR) {
                    Ok(()) | Err(Errno::NOENT) => {}
                    Err(Errno::NOTEMPTY) => {
                        if done.retries >= PURGE_RETRY_LIMIT {
                            return Err(Errno::NOTEMPTY.into());
                        }
                        done.retries += 1;
                        match names(&done.fd) {
                            Ok(children) => {
                                done.children = children;
                                stack.push(done);
                            }
                            Err(Errno::NOENT) => {}
                            Err(error) => return Err(error.into()),
                        }
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            continue;
        };
        let deep = stack.len() >= OPEN_LEVELS;
        match descend(stack[top].fd.as_fd(), &child, root, deep)? {
            Step::Level(level) => stack.push(level),
            Step::Hoisted(hoisted) => pending.push(hoisted),
            Step::Gone => {}
        }
    }
    Ok(())
}

pub(crate) fn purge(parent: BorrowedFd<'_>, name: &OsStr) -> Result<()> {
    let Step::Level(Level { fd, children, .. }) = descend(parent, name, parent, false)? else {
        return Ok(());
    };
    let mut pending = children;
    let mut retries = 0;
    loop {
        while let Some(next) = pending.pop() {
            purge_one(fd.as_fd(), &next, &mut pending)?;
        }
        match unlinkat(parent, name, AtFlags::REMOVEDIR) {
            Ok(()) | Err(Errno::NOENT) => return Ok(()),
            Err(Errno::NOTEMPTY) => {
                if retries >= PURGE_RETRY_LIMIT {
                    return Err(Errno::NOTEMPTY.into());
                }
                retries += 1;
                match names(&fd) {
                    Ok(names) => pending.extend(names),
                    Err(Errno::NOENT) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            Err(error) => return Err(error.into()),
        }
    }
}
