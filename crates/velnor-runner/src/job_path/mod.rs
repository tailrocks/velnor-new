// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod anchor;
mod reach;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use rustix::fs::{AtFlags, FileType, readlinkat, statat};
use rustix::io::Errno;

use crate::broker::safe_fs::search_path;
use crate::exec::StepContext;
use reach::{Last, Reached};

pub(crate) struct JobRoots {
    roots: Vec<Root>,
}

struct Root {
    label: &'static str,
    shown: PathBuf,
    spellings: Vec<PathBuf>,
    real: PathBuf,
    handle: OwnedFd,
}

pub(crate) struct Slot {
    pub(crate) parent: OwnedFd,
    pub(crate) name: OsString,
    pub(crate) real: PathBuf,
}

pub(crate) struct Entry {
    pub(crate) dev_ino: (i128, i128),
    pub(crate) link: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum PathError {
    #[error(
        "{} resolves to {}, outside the directories a job may use ({roots})",
        path.display(),
        reached.display()
    )]
    Outside {
        path: PathBuf,
        reached: PathBuf,
        roots: String,
    },
    #[error(
        "{}: {} is missing behind a link, and a job path never writes through a link",
        path.display(),
        at.display()
    )]
    BehindLink { path: PathBuf, at: PathBuf },
    #[error("{}: too many symbolic links", path.display())]
    Links { path: PathBuf },
    #[error("{}: {} is not a directory", path.display(), at.display())]
    NotDirectory { path: PathBuf, at: PathBuf },
    #[error("{}: not a regular file", path.display())]
    NotRegular { path: PathBuf },
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

pub(crate) fn clean_cur(path: &Path) -> PathBuf {
    let mut cleaned = PathBuf::new();
    for component in path.components() {
        if component != Component::CurDir {
            cleaned.push(component);
        }
    }
    cleaned
}

pub(crate) fn lexical(path: &Path) -> PathBuf {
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

impl Root {
    fn open(label: &'static str, shown: PathBuf) -> Option<Self> {
        if !shown.is_absolute() {
            return None;
        }
        let configured = lexical(&shown);
        let real = fs::canonicalize(&configured).ok()?;
        real.parent()?;
        let handle = search_path(&real).ok()?;
        let mut spellings = vec![real.clone()];
        if configured != real {
            spellings.push(configured);
        }
        Some(Self {
            label,
            shown,
            spellings,
            real,
            handle,
        })
    }
}

impl JobRoots {
    pub(crate) fn open(workspace: &Path, temp: &Path, tool_cache: &Path) -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let listed = [
            ("workspace", Some(workspace.to_path_buf())),
            ("runner temp", Some(temp.to_path_buf())),
            ("tool cache", Some(tool_cache.to_path_buf())),
            ("home", home),
        ];
        Self {
            roots: listed
                .into_iter()
                .filter_map(|(label, path)| Root::open(label, path?))
                .collect(),
        }
    }

    pub(crate) fn for_step(ctx: &StepContext<'_>) -> Arc<Self> {
        Arc::new(Self::open(ctx.workspace, ctx.temp, ctx.tool_cache))
    }

    #[cfg(test)]
    pub(crate) fn only(path: &Path) -> Self {
        Self {
            roots: Root::open("test", path.to_path_buf()).into_iter().collect(),
        }
    }

    pub(crate) fn listing(&self) -> String {
        let shown: Vec<String> = self
            .roots
            .iter()
            .map(|root| format!("{} {}", root.label, root.shown.display()))
            .collect();
        shown.join(", ")
    }

    pub(crate) fn directory(
        &self,
        path: &Path,
        create: bool,
    ) -> Result<Option<(OwnedFd, PathBuf)>, PathError> {
        Ok(match self.reach(path, create, Last::Directory)? {
            Some(Reached::Directory(handle, real)) => Some((handle, real)),
            _ => None,
        })
    }

    pub(crate) fn slot(&self, path: &Path, create: bool) -> Result<Option<Slot>, PathError> {
        Ok(match self.reach(path, create, Last::Slot)? {
            Some(Reached::Slot(slot)) => Some(slot),
            _ => None,
        })
    }

    pub(crate) fn resolve(&self, path: &Path) -> Result<Option<Slot>, PathError> {
        Ok(match self.reach(path, false, Last::Target)? {
            Some(Reached::Slot(slot)) => Some(slot),
            _ => None,
        })
    }

    pub(crate) fn exists(&self, path: &Path) -> Result<bool, PathError> {
        let Some(slot) = self.slot(path, false)? else {
            return Ok(false);
        };
        match statat(&slot.parent, &slot.name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(_) => Ok(true),
            Err(Errno::NOENT) => Ok(false),
            Err(error) => Err(PathError::Io {
                path: slot.real,
                source: error.into(),
            }),
        }
    }

    pub(crate) fn inspect(&self, path: &Path) -> Result<Option<Entry>, PathError> {
        let Some(slot) = self.slot(path, false)? else {
            return Ok(None);
        };
        let stat = match statat(&slot.parent, &slot.name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => stat,
            Err(Errno::NOENT) => return Ok(None),
            Err(error) => {
                return Err(PathError::Io {
                    path: slot.real,
                    source: error.into(),
                });
            }
        };
        let link = if FileType::from_raw_mode(stat.st_mode) == FileType::Symlink {
            let target = readlinkat(&slot.parent, &slot.name, Vec::new()).map_err(|error| {
                PathError::Io {
                    path: slot.real.clone(),
                    source: error.into(),
                }
            })?;
            Some(PathBuf::from(OsString::from_vec(target.into_bytes())))
        } else {
            None
        };
        Ok(Some(Entry {
            dev_ino: (i128::from(stat.st_dev), i128::from(stat.st_ino)),
            link,
        }))
    }

    pub(crate) fn anchor_names(
        &self,
        asked: &Path,
        at: &Path,
    ) -> Result<(PathBuf, VecDeque<OsString>), PathError> {
        self.split_names(asked, at)
    }

    pub(crate) fn step_above(
        &self,
        asked: &Path,
        at: PathBuf,
        queue: &mut VecDeque<OsString>,
    ) -> Result<PathBuf, PathError> {
        self.reenter_names(asked, at, queue)
    }

    pub(crate) fn file(&self, path: &Path) -> Result<File, PathError> {
        match self.reach(path, false, Last::File)? {
            Some(Reached::File(file)) => Ok(file),
            _ => Err(PathError::Io {
                path: path.to_path_buf(),
                source: io::ErrorKind::NotFound.into(),
            }),
        }
    }
}
