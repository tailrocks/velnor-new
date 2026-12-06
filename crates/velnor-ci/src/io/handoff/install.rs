// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io;
use std::path::Path;

use crate::error::CiError;

const SIBLING: &str = ".db.velnor-";

pub(super) fn replace_database(staged: &Path, destination: &Path) -> Result<(), CiError> {
    let parent = destination
        .parent()
        .ok_or_else(|| CiError::new(format!("{} has no parent", destination.display())))?;
    let fail = |what: &str, e: io::Error| {
        CiError::new(format!("cannot {what} {}: {e}", destination.display()))
    };
    fs::create_dir_all(parent).map_err(|e| fail("create the parent of", e))?;
    remove_stale(parent);
    let tag = super::unique("");
    let fresh = parent.join(format!("{SIBLING}new{tag}"));
    let old = parent.join(format!("{SIBLING}old{tag}"));
    if fs::rename(staged, &fresh).is_err() {
        copy_tree(staged, &fresh).map_err(|e| {
            drop(fs::remove_dir_all(&fresh));
            fail("copy the restored sources to", e)
        })?;
    }
    let existed = fs::symlink_metadata(destination).is_ok();
    if existed {
        fs::rename(destination, &old).map_err(|e| {
            drop(fs::remove_dir_all(&fresh));
            fail("move aside", e)
        })?;
    }
    if let Err(e) = fs::rename(&fresh, destination) {
        if existed {
            drop(fs::rename(&old, destination));
        }
        drop(fs::remove_dir_all(&fresh));
        return Err(fail("replace", e));
    }
    if existed {
        drop(fs::remove_dir_all(&old));
    }
    Ok(())
}

fn remove_stale(parent: &Path) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        if entry.file_name().to_string_lossy().starts_with(SIBLING) {
            drop(fs::remove_dir_all(entry.path()));
        }
    }
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}
