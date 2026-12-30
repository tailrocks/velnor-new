// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/executor.rs

use std::ffi::OsString;
use std::fs::File;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rustix::fs::{AtFlags, FileType, Mode, openat, statat};
use rustix::io::Errno;

use super::Walk;
use crate::expr::anchor::{Anchor, READ_ENTRY, open_directory_below};
use crate::expr::glob::DirLinks;
use crate::expr::pattern::{GlobError, operation};
use crate::expr::walk_entry::{Child, Found, Hint, Visit, kind_of};
use crate::job_path::{JobRoots, PathError};

type Opened = Option<(Rc<OwnedFd>, OsString, PathBuf)>;

fn refused(error: &PathError) -> GlobError {
    GlobError::Outside(error.to_string())
}

pub(super) fn locate(
    roots: &JobRoots,
    candidate: &Path,
) -> Result<Option<(PathBuf, Child)>, GlobError> {
    let slot = match roots.slot(candidate, false) {
        Ok(Some(slot)) => slot,
        Ok(None) => return Ok(None),
        Err(error) => return Err(refused(&error)),
    };
    match statat(&slot.parent, &slot.name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => Ok(Some((
            slot.real,
            Child {
                anchor: Anchor::root(Rc::new(slot.parent)),
                name: slot.name,
                hint: Hint::Unknown,
            },
        ))),
        Err(Errno::NOENT) => Ok(None),
        Err(error) => Err(GlobError::io(operation::LSTAT, &slot.real, error.into())),
    }
}

impl Walk<'_> {
    pub(super) fn real_directory(&self, path: &Path) -> Result<Option<PathBuf>, GlobError> {
        let Some(roots) = self.options.within else {
            return self.canonical(path);
        };
        match roots.directory(path, false) {
            Ok(Some((_, real))) => Ok(Some(real)),
            Ok(None) => Ok(None),
            Err(error) => Err(refused(&error)),
        }
    }

    fn resolve_within(&self, roots: &JobRoots, visit: &Visit) -> Result<Opened, GlobError> {
        match roots.resolve(&visit.path) {
            Ok(Some(slot)) => Ok(Some((Rc::new(slot.parent), slot.name, slot.real))),
            Err(PathError::Outside { reached, roots, .. })
                if visit.matched || self.enters_links(visit) =>
            {
                Err(refused(&PathError::Outside {
                    path: visit.path.clone(),
                    reached,
                    roots,
                }))
            }
            Ok(None) | Err(PathError::Outside { .. }) => Ok(None),
            Err(error) => Err(refused(&error)),
        }
    }

    fn resolve_target(&mut self, visit: &Visit) -> Result<Opened, GlobError> {
        if let Some(roots) = self.options.within {
            return self.resolve_within(roots, visit);
        }
        let Some(real) = self.canonical(&visit.path)? else {
            return Ok(None);
        };
        let Ok(inside) = real.strip_prefix(self.workspace) else {
            return Ok(None);
        };
        let (Some(name), Some(directory)) = (inside.file_name(), inside.parent()) else {
            return Ok(None);
        };
        let top = self.root()?;
        match open_directory_below(&top, directory.iter()) {
            Ok(parent) => Ok(Some((parent, name.to_owned(), real))),
            Err((Errno::NOENT, _)) if self.lenient() => Ok(None),
            Err((error, walked)) => Err(self.below_error(error, &walked)),
        }
    }

    pub(super) fn follow(&mut self, visit: &Visit) -> Result<Option<Found>, GlobError> {
        let Some((parent, name, real)) = self.resolve_target(visit)? else {
            return Ok(None);
        };
        self.seam.before_open(&real);
        let fd = match openat(&*parent, &name, READ_ENTRY, Mode::empty()) {
            Ok(fd) => fd,
            Err(Errno::NOENT) if self.lenient() => return Ok(None),
            Err(Errno::NXIO | Errno::OPNOTSUPP) => return self.not_regular_file(&real),
            Err(error) => return Err(GlobError::io(operation::OPENAT, &real, error.into())),
        };
        match kind_of(&fd, &real)? {
            FileType::Directory if self.enters_links(visit) && !visit.reals.contains(&real) => {
                let mut reals = visit.reals.clone();
                reals.push(real.clone());
                let entered = Visit {
                    root: visit.root,
                    path: visit.path.clone(),
                    reals,
                    comps: visit.comps.clone(),
                    anchor: Anchor::root(parent),
                    name,
                    hint: Hint::Directory,
                    matched: visit.matched,
                    partial: true,
                    missing_ok: false,
                };
                self.push_children(&entered, fd)?;
                Ok(None)
            }
            FileType::Directory => Ok(None),
            _ if !visit.matched => Ok(None),
            FileType::RegularFile => Ok(Some(Found {
                root: visit.root,
                path: match self.options.links {
                    DirLinks::Follow => visit.path.clone(),
                    DirLinks::Ignore => real,
                },
                file: File::from(fd),
            })),
            _ => self.not_regular_file(&real),
        }
    }
}
