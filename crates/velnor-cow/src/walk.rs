// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use rustix::fd::OwnedFd;
use rustix::fs::{Mode, OFlags, openat};

pub(crate) fn open_dir_in(dir: &OwnedFd, name: &std::ffi::CStr) -> io::Result<OwnedFd> {
    Ok(openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}

fn component_name(name: &std::ffi::OsStr) -> io::Result<CString> {
    CString::new(name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "interior NUL"))
}

fn descend(mut current: OwnedFd, rel: &Path) -> io::Result<OwnedFd> {
    for component in rel.components() {
        let Component::Normal(name) = component else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "relative directory path component",
            ));
        };
        let name = component_name(name)?;
        current = open_dir_in(&current, &name)?;
    }
    Ok(current)
}

fn ascend(mut current: OwnedFd, steps: usize) -> io::Result<OwnedFd> {
    for _ in 0..steps {
        current = openat(
            &current,
            c"..",
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
    }
    Ok(current)
}

pub(crate) struct DirWalker<'a> {
    root: &'a OwnedFd,
    cached: Option<(PathBuf, OwnedFd)>,
    allow_parent: bool,
}

impl<'a> DirWalker<'a> {
    pub(crate) fn new(root: &'a OwnedFd, allow_parent: bool) -> Self {
        Self {
            root,
            cached: None,
            allow_parent,
        }
    }

    pub(crate) fn open(&mut self, rel: &Path) -> io::Result<OwnedFd> {
        let opened = match self.cached.take() {
            Some((cached, fd)) if cached == rel => fd,
            Some((cached, fd)) => self.reuse_or_walk(&cached, fd, rel)?,
            None => descend(self.root.try_clone()?, rel)?,
        };
        let copy = opened.try_clone()?;
        self.cached = Some((rel.to_path_buf(), opened));
        Ok(copy)
    }

    fn reuse_or_walk(&self, cached: &Path, fd: OwnedFd, rel: &Path) -> io::Result<OwnedFd> {
        if let Ok(rest) = rel.strip_prefix(cached)
            && !rest.as_os_str().is_empty()
        {
            return descend(fd, rest);
        }
        if self.allow_parent && cached.starts_with(rel) {
            let steps = cached.components().count() - rel.components().count();
            return ascend(fd, steps);
        }
        descend(self.root.try_clone()?, rel)
    }
}
