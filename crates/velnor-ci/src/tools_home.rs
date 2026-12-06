// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::tools_local::HOME_PATHS;

const UNSAFE_PATH: &str =
    "a tool directory or one of its parents is a symlink or leaves HOME, so it is left alone";
const UNSAFE_HOME: &str =
    "HOME is a symlink, not absolute or the filesystem root, so no tool directory is touched";

pub(crate) type Located = Result<Option<PathBuf>, &'static str>;

pub(crate) struct Roots {
    pub(crate) home: PathBuf,
    pub(crate) found: Vec<(&'static str, Located)>,
}

pub(crate) fn check_home(home: &Path) -> Result<PathBuf, &'static str> {
    let home: PathBuf = home.components().collect();
    let linked =
        fs::symlink_metadata(&home).map_or(true, |metadata| metadata.file_type().is_symlink());
    if !home.is_absolute()
        || linked
        || fs::canonicalize(&home).map_or(true, |real| real.parent().is_none())
    {
        return Err(UNSAFE_HOME);
    }
    Ok(home)
}

fn locate(home: &Path, relative: &str) -> Located {
    let mut path = home.to_path_buf();
    for part in Path::new(relative).components() {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() => return Err(UNSAFE_PATH),
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(UNSAFE_PATH),
        }
    }
    Ok(Some(path))
}

pub(crate) fn roots(home: &Path) -> Result<Roots, &'static str> {
    let home = check_home(home)?;
    let found = HOME_PATHS
        .iter()
        .map(|path| (*path, locate(&home, path)))
        .collect();
    Ok(Roots { home, found })
}

impl Roots {
    pub(crate) fn all(&self) -> Result<Vec<(&'static str, Option<PathBuf>)>, &'static str> {
        self.found
            .iter()
            .map(|(path, located)| located.clone().map(|root| (*path, root)))
            .collect()
    }
}
