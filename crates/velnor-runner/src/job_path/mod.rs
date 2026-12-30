// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod anchor;
mod reach;
#[cfg(feature = "test-support")]
mod seam;
mod temp;

pub(crate) use temp::{PinnedDir, PinnedTemp};

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use rustix::fs::{Access, AtFlags, FileType, Mode, OFlags, accessat, open, readlinkat, statat};
use rustix::io::Errno;

use crate::broker::safe_fs::search_path;
use reach::{Last, Reached};

#[derive(Debug)]
pub(crate) struct JobRoots {
    roots: Vec<Root>,
    temp: usize,
    control: Option<Arc<ControlDir>>,
}

#[derive(Debug)]
pub(crate) struct ControlDir {
    parent: PinnedDir,
    name: OsString,
    dir: PinnedDir,
    shown: PathBuf,
}

impl Drop for ControlDir {
    fn drop(&mut self) {
        let _ = crate::broker::safe_fs::purge(self.parent.as_fd(), &self.name);
    }
}

fn control_directory(temp: &Path) -> Result<Arc<ControlDir>, PathError> {
    let parent_error = |path: &Path, reason: String| PathError::ControlParent {
        path: path.to_path_buf(),
        reason,
    };
    let parent_path = temp
        .parent()
        .ok_or_else(|| parent_error(temp, "it has no parent".to_owned()))?;
    let parent_fd = open(
        parent_path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|source| parent_error(parent_path, source.to_string()))?;
    let parent = PinnedDir::new(parent_fd);
    let text = format!(".velnor-command-{}", uuid::Uuid::new_v4());
    let shown = parent_path.join(&text);
    let dir = parent
        .create_private_child(&text)
        .map_err(|source| parent_error(parent_path, source.to_string()))?;
    Ok(Arc::new(ControlDir {
        parent,
        name: OsString::from(text),
        dir,
        shown,
    }))
}

#[derive(Debug)]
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
    pub(crate) directory: bool,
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
    #[error("the {label} root {} cannot be opened: {reason}", path.display())]
    RootOpen {
        label: &'static str,
        path: PathBuf,
        reason: String,
    },
    #[error(
        "the runner temp parent {} must allow a new private job control directory: {reason}",
        path.display()
    )]
    ControlParent { path: PathBuf, reason: String },
}

fn root_error(label: &'static str, path: &Path, reason: impl std::fmt::Display) -> PathError {
    PathError::RootOpen {
        label,
        path: path.to_path_buf(),
        reason: reason.to_string(),
    }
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
    fn open(label: &'static str, shown: PathBuf) -> Result<Self, PathError> {
        if !shown.is_absolute() {
            return Err(root_error(label, &shown, "it is not an absolute path"));
        }
        let real = fs::canonicalize(&shown).map_err(|source| root_error(label, &shown, source))?;
        if real.parent().is_none() {
            return Err(root_error(label, &shown, "it is the filesystem root"));
        }
        let handle = search_path(&real).map_err(|source| root_error(label, &shown, source))?;
        accessat(&handle, ".", Access::EXEC_OK, AtFlags::empty())
            .map_err(|source| root_error(label, &shown, source))?;
        let mut spellings = vec![real.clone()];
        if shown != real {
            spellings.push(shown.clone());
        }
        Ok(Self {
            label,
            shown,
            spellings,
            real,
            handle,
        })
    }

    fn open_optional(label: &'static str, path: Option<OsString>) -> Option<Self> {
        Self::open(label, PathBuf::from(path?)).ok()
    }
}

impl JobRoots {
    pub(crate) fn open(
        workspace: &Path,
        temp: &Path,
        tool_cache: &Path,
    ) -> Result<Self, PathError> {
        let mut roots = vec![
            Root::open("workspace", workspace.to_path_buf())?,
            Root::open("runner temp", temp.to_path_buf())?,
            Root::open("tool cache", tool_cache.to_path_buf())?,
        ];
        let temp_index = 1;
        if let Some(home) = Root::open_optional("home", std::env::var_os("HOME")) {
            roots.push(home);
        }
        let control = Some(control_directory(&roots[temp_index].real)?);
        Ok(Self {
            roots,
            temp: temp_index,
            control,
        })
    }

    #[cfg(test)]
    pub(crate) fn only(path: &Path) -> Self {
        let roots: Vec<Root> = Root::open("test", path.to_path_buf()).into_iter().collect();
        Self {
            roots,
            temp: 0,
            control: None,
        }
    }

    pub(crate) fn held_control(&self) -> Option<Arc<ControlDir>> {
        self.control.clone()
    }

    pub(crate) fn temp_dir(&self) -> Result<PinnedTemp, PathError> {
        let root = self
            .roots
            .get(self.temp)
            .ok_or_else(|| PathError::RootOpen {
                label: "runner temp",
                path: PathBuf::new(),
                reason: "the job has no pinned temp root".to_owned(),
            })?;
        let handle = root.handle.try_clone().map_err(|source| PathError::Io {
            path: root.shown.clone(),
            source,
        })?;
        let control = self.control.as_ref().ok_or_else(|| {
            root_error(
                "job control",
                &root.shown,
                "the job has no control directory",
            )
        })?;
        let control_handle = control.dir.try_clone().map_err(|source| PathError::Io {
            path: control.shown.clone(),
            source,
        })?;
        Ok(PinnedTemp::new(
            handle,
            root.shown.clone(),
            control_handle,
            control.shown.clone(),
        ))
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
            directory: FileType::from_raw_mode(stat.st_mode) == FileType::Directory,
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
