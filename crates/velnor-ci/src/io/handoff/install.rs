// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io;
use std::path::Path;

use crate::error::CiError;
use crate::handoff::public_registry;
use crate::io::clone_file::Clones;

const SIBLING: &str = ".velnor-tree-";

pub(super) fn replace_tree(
    staged: &Path,
    destination: &Path,
    keep_public: bool,
) -> Result<(), CiError> {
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
        if keep_public {
            carry_public(&old, destination).map_err(|e| fail("keep the public registry of", e))?;
        }
        drop(fs::remove_dir_all(&old));
    }
    Ok(())
}

fn carry_public(replaced: &Path, destination: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(replaced).is_ok_and(|meta| meta.is_dir()) {
        return Ok(());
    }
    for entry in fs::read_dir(replaced)? {
        let entry = entry?;
        let name = entry.file_name();
        let target = destination.join(&name);
        if name.to_str().is_some_and(public_registry)
            && entry.file_type()?.is_dir()
            && fs::symlink_metadata(&target).is_err()
        {
            fs::rename(entry.path(), target)?;
        }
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
            Clones::default().file(&entry.path(), &target)?;
        }
    }
    Ok(())
}
