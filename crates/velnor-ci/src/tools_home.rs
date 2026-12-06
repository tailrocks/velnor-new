// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use velnor_model::TOOLS_STAGE_DIR;

use crate::tools_local::HOME_PATHS;
use crate::tree_removal::remove_tree;

const COPY: &str = "/bin/cp";
pub(crate) const CARGO_BIN: &str = ".cargo/bin";

const UNSAFE_PATH: &str =
    "a tool directory or one of its parents is a symlink or leaves HOME, so it is left alone";
const UNSAFE_HOME: &str = "HOME is a symlink, not absolute, dotted or the filesystem root, so no tool directory is touched";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    Home(PathBuf),
    Parent(PathBuf),
    Leaf(PathBuf),
    Unreadable(PathBuf, &'static str),
}

impl Refusal {
    pub(crate) fn reason(&self) -> &'static str {
        match self {
            Self::Home(_) => UNSAFE_HOME,
            Self::Parent(_) | Self::Leaf(_) | Self::Unreadable(..) => UNSAFE_PATH,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Home(path) => write!(
                out,
                "tools caching does not support a symlinked, relative, root or dotted (`.` or `..`) HOME ({}); make it a real directory",
                path.display()
            ),
            Self::Parent(path) => write!(
                out,
                "tools caching does not support a symlinked {}; make it a real directory",
                path.display()
            ),
            Self::Unreadable(path, why) => {
                write!(out, "tools caching cannot read {}: {why}", path.display())
            }
            Self::Leaf(path) => write!(
                out,
                "the restored {} is a symlink, so it is unlinked and never followed",
                path.display()
            ),
        }
    }
}

pub(crate) type Located = Result<Option<PathBuf>, Refusal>;

pub(crate) struct Roots {
    pub(crate) home: PathBuf,
    pub(crate) found: Vec<(&'static str, Located)>,
}

pub(crate) fn check_home(home: &Path) -> Result<PathBuf, Refusal> {
    let home: PathBuf = home.components().collect();
    let linked =
        fs::symlink_metadata(&home).map_or(true, |metadata| metadata.file_type().is_symlink());
    let dotted = home
        .components()
        .any(|part| matches!(part, Component::ParentDir | Component::CurDir));
    if !home.is_absolute()
        || dotted
        || linked
        || fs::canonicalize(&home).map_or(true, |real| real.parent().is_none())
    {
        return Err(Refusal::Home(home));
    }
    Ok(home)
}

pub(crate) fn locate(home: &Path, relative: &str) -> Located {
    let parts: Vec<_> = Path::new(relative).components().collect();
    let mut path = home.to_path_buf();
    for (index, part) in parts.iter().enumerate() {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(if index + 1 == parts.len() {
                    Refusal::Leaf(path)
                } else {
                    Refusal::Parent(path)
                });
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                let why = match error.kind() {
                    ErrorKind::NotADirectory => "a parent is not a directory",
                    ErrorKind::PermissionDenied => "permission denied",
                    _ => "it cannot be read",
                };
                return Err(Refusal::Unreadable(path, why));
            }
        }
    }
    Ok(Some(path))
}

pub(crate) fn roots(home: &Path) -> Result<Roots, Refusal> {
    let home = check_home(home)?;
    let found = HOME_PATHS
        .iter()
        .map(|path| (*path, locate(&home, path)))
        .collect();
    Ok(Roots { home, found })
}

impl Roots {
    pub(crate) fn all(&self) -> Result<Vec<(&'static str, Option<PathBuf>)>, Refusal> {
        self.found
            .iter()
            .map(|(path, located)| located.clone().map(|root| (*path, root)))
            .collect()
    }
}

pub(crate) fn stage_dir(temp: &Path) -> PathBuf {
    temp.join(TOOLS_STAGE_DIR)
}

pub(crate) fn locate_stage(temp: &Path) -> Located {
    locate(temp, TOOLS_STAGE_DIR)
}

pub(crate) fn clear_stage(temp: &Path) -> Result<(), Refusal> {
    let (target, link) = match locate_stage(temp) {
        Ok(Some(stage)) => (stage, false),
        Ok(None) => return Ok(()),
        Err(Refusal::Leaf(stage)) => (stage, true),
        Err(other) => return Err(other),
    };
    let removed = if link {
        fs::remove_file(&target)
    } else {
        remove_tree(&target)
    };
    removed.map_err(|_| Refusal::Unreadable(target, "it could not be removed"))
}

pub(crate) fn copy_tree(from: &Path, to: &Path) -> bool {
    fs::create_dir_all(to).is_ok()
        && Command::new(COPY)
            .arg("-a")
            .arg(format!("{}/.", from.display()))
            .arg(to)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
}
