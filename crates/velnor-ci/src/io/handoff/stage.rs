// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

use crate::cli::SourcesStageArgs;
use crate::error::CiError;
use crate::handoff::{CARGO_TREES, POLICY_TREE};

pub(super) fn run(args: &SourcesStageArgs) -> Result<String, CiError> {
    let temp = super::runner_temp()?;
    let cargo = super::cargo_home()?;
    let stage = super::stage_directory(&temp, &args.job_key);
    let parent = stage
        .parent()
        .ok_or_else(|| CiError::new("the stage directory has no parent"))?;
    let fail = |what: &str, e: io::Error| CiError::new(format!("cannot {what}: {e}"));
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)
        .map_err(|e| fail(&format!("create {}", parent.display()), e))?;
    if args.empty && args.reduced_policy {
        return Err(CiError::new(
            "sources stage takes either --empty or --reduced-policy, not both",
        ));
    }
    if fs::symlink_metadata(&stage).is_ok() {
        return Err(CiError::new(format!(
            "{} exists; a stage is made once per job",
            stage.display()
        )));
    }
    let partial = parent.join(super::unique(".partial"));
    let copied = fs::DirBuilder::new()
        .mode(0o700)
        .create(&partial)
        .and_then(|()| {
            if args.empty {
                Ok(())
            } else if args.reduced_policy {
                let workspace = std::env::current_dir().map_err(io::Error::other)?;
                super::reduced::build(&workspace, &partial.join(POLICY_TREE))
                    .map_err(io::Error::other)
            } else {
                copy_trees(&cargo, &partial)
            }
        })
        .and_then(|()| fs::rename(&partial, &stage));
    if let Err(e) = copied {
        drop(fs::remove_dir_all(&partial));
        return Err(fail(&format!("stage {}", args.job_key), e));
    }
    Ok(format!("Staged {} for {}\n", stage.display(), args.job_key))
}

fn copy_trees(cargo: &Path, stage: &Path) -> io::Result<()> {
    for tree in CARGO_TREES {
        let from = cargo.join(tree);
        match fs::symlink_metadata(&from) {
            Ok(meta) if meta.is_dir() => copy_tree(&from, &stage.join(tree))?,
            Ok(_) => return Err(not_plain(&from)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn not_plain(path: &Path) -> io::Error {
    io::Error::other(format!(
        "{} is a symbolic link or another entry that is not a regular file or directory",
        path.display()
    ))
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let path = entry.path();
        let target = to.join(entry.file_name());
        let kind = fs::symlink_metadata(&path)?.file_type();
        if kind.is_dir() {
            copy_tree(&path, &target)?;
        } else if kind.is_file() {
            fs::copy(&path, &target)?;
        } else {
            return Err(not_plain(&path));
        }
    }
    Ok(())
}
