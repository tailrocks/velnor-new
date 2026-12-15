// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use rustix::fs::{Mode, OFlags, fstat, open};
use rustix::io::Errno;

use super::binary::nofollow::{linked, open_file_below};
use super::binary::{expected_digest, sha256_hex};
use super::source::job_home;
use crate::exec::ExecError;

fn open_directory(path: &Path) -> Result<OwnedFd, ExecError> {
    match open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(opened) => Ok(opened),
        Err(Errno::LOOP | Errno::NOTDIR) => Err(linked(path)),
        Err(error) => Err(ExecError::io(
            format!("open {}", path.display()),
            error.into(),
        )),
    }
}

fn same_directory(held: &OwnedFd, path: &Path) -> Result<(), ExecError> {
    let opened = open_directory(path)?;
    let held = fstat(held)
        .map_err(|error| ExecError::io(format!("stat {}", path.display()), error.into()))?;
    let opened = fstat(&opened)
        .map_err(|error| ExecError::io(format!("stat {}", path.display()), error.into()))?;
    if held.st_dev == opened.st_dev && held.st_ino == opened.st_ino {
        Ok(())
    } else {
        Err(linked(path))
    }
}

async fn confirm_binary(binary: &Path) -> Result<(), ExecError> {
    let home = job_home().await?;
    let version = binary
        .parent()
        .and_then(|parent| parent.file_name())
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            ExecError::Invalid(format!(
                "mise policy: {} is not the verified mise binary",
                binary.display()
            ))
        })?;
    let expected = expected_digest(version)?;
    let binary = binary.to_path_buf();
    let shown = binary.clone();
    let file = tokio::task::spawn_blocking(move || open_file_below(&home, &binary))
        .await
        .map_err(|error| ExecError::Invalid(format!("mise install directory task: {error}")))??;
    let actual = sha256_hex(file, &shown).await?;
    if actual.eq_ignore_ascii_case(&expected) {
        Ok(())
    } else {
        Err(ExecError::Invalid(format!(
            "mise policy: {} is not the verified mise binary",
            shown.display()
        )))
    }
}

pub(super) async fn before_exec(
    job: bool,
    program: &str,
    homes: &[(PathBuf, OwnedFd)],
) -> Result<(), ExecError> {
    if !job {
        return Ok(());
    }
    let roots: Vec<PathBuf> = homes.iter().map(|(path, _)| path.clone()).collect();
    for (path, descriptor) in homes {
        let path = path.clone();
        let held = descriptor
            .try_clone()
            .map_err(|source| ExecError::io(format!("duplicate {}", path.display()), source))?;
        let checked = path.clone();
        tokio::task::spawn_blocking(move || same_directory(&held, &checked))
            .await
            .map_err(|error| {
                ExecError::Invalid(format!("mise install directory task: {error}"))
            })??;
        super::binary::nofollow::refuse_escaping(descriptor, &path, &roots).await?;
    }
    confirm_binary(Path::new(program)).await
}
