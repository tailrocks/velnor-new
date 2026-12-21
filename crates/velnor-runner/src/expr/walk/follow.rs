// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/executor.rs

use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rustix::fs::{FileType, Mode, openat};
use rustix::io::Errno;

use super::Walk;
use crate::expr::anchor::{Anchor, READ_ENTRY, open_directory_below};
use crate::expr::glob::DirLinks;
use crate::expr::pattern::{GlobError, operation};
use crate::expr::walk_entry::{Child, Found, Hint, Visit, kind_of};
use crate::job_path::{JobRoots, PathError};

type Opened = Option<(Rc<OwnedFd>, OsString)>;

fn refused(error: &PathError) -> GlobError {
    GlobError::Outside(error.to_string())
}

pub(super) fn locate(
    roots: &JobRoots,
    candidate: PathBuf,
) -> Result<Option<(PathBuf, Child)>, GlobError> {
    match roots.slot(&candidate, false) {
        Ok(Some(slot)) => Ok(Some((
            candidate,
            Child {
                anchor: Anchor::root(Rc::new(slot.parent)),
                name: slot.name,
                hint: Hint::Unknown,
            },
        ))),
        Ok(None) => Ok(None),
        Err(error) => Err(refused(&error)),
    }
}

impl Walk<'_> {
    fn reads(&self, visit: &Visit, real: &Path) -> bool {
        match fs::metadata(real) {
            Ok(meta) if meta.is_dir() => self.enters_links(visit),
            Ok(meta) => visit.matched && meta.is_file(),
            Err(_) => false,
        }
    }

    fn open_within(
        &self,
        roots: &JobRoots,
        visit: &Visit,
        real: &Path,
    ) -> Result<Opened, GlobError> {
        match roots.slot(real, false) {
            Ok(Some(slot)) => Ok(Some((Rc::new(slot.parent), slot.name))),
            Ok(None) if self.lenient() => Ok(None),
            Ok(None) => Err(GlobError::io(
                operation::OPENAT,
                real,
                io::ErrorKind::NotFound.into(),
            )),
            Err(PathError::Outside { reached, roots, .. }) if self.reads(visit, real) => {
                Err(refused(&PathError::Outside {
                    path: visit.path.clone(),
                    reached,
                    roots,
                }))
            }
            Err(PathError::Outside { .. }) => Ok(None),
            Err(error) => Err(refused(&error)),
        }
    }

    fn open_parent(&mut self, visit: &Visit, real: &Path) -> Result<Opened, GlobError> {
        if let Some(roots) = self.options.within {
            return self.open_within(roots, visit, real);
        }
        let Ok(inside) = real.strip_prefix(self.workspace) else {
            return Ok(None);
        };
        let (Some(name), Some(directory)) = (inside.file_name(), inside.parent()) else {
            return Ok(None);
        };
        let top = self.root()?;
        match open_directory_below(&top, directory.iter()) {
            Ok(parent) => Ok(Some((parent, name.to_owned()))),
            Err((Errno::NOENT, _)) if self.lenient() => Ok(None),
            Err((error, walked)) => Err(self.below_error(error, &walked)),
        }
    }

    pub(super) fn follow(&mut self, visit: &Visit) -> Result<Option<Found>, GlobError> {
        let Some(real) = self.canonical(&visit.path)? else {
            return Ok(None);
        };
        let Some((parent, name)) = self.open_parent(visit, &real)? else {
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
