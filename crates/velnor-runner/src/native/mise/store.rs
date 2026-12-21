// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use rustix::fs::{FileType, Mode, OFlags, fstat, open};
use rustix::io::Errno;

use super::binary::nofollow::{create_below, linked, open_file};
use super::binary::sha256_hex;
use crate::exec::ExecError;

mod escape;

pub(super) struct JobStore {
    home: PathBuf,
    roots: Vec<(PathBuf, OwnedFd)>,
    binary: PathBuf,
    digest: String,
}

fn task_failed(error: &tokio::task::JoinError) -> ExecError {
    ExecError::Invalid(format!("mise job store check task: {error}"))
}

fn same_directory(path: &Path, held: &OwnedFd) -> Result<(), ExecError> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let opened = match open(path, flags, Mode::empty()) {
        Ok(opened) => opened,
        Err(Errno::LOOP | Errno::NOTDIR | Errno::NOENT) => return Err(linked(path)),
        Err(error) => {
            return Err(ExecError::io(
                format!("open {}", path.display()),
                error.into(),
            ));
        }
    };
    let stat = |descriptor: &OwnedFd| {
        fstat(descriptor)
            .map(|stat| (stat.st_dev, stat.st_ino))
            .map_err(|error| ExecError::io(format!("stat {}", path.display()), error.into()))
    };
    if stat(held)? == stat(&opened)? {
        Ok(())
    } else {
        Err(linked(path))
    }
}

impl JobStore {
    pub(super) async fn create(
        home: &Path,
        roots: [&Path; 3],
        binary: &Path,
        digest: String,
    ) -> Result<Self, ExecError> {
        let mode = Mode::from_raw_mode(0o755);
        let mut held = Vec::with_capacity(roots.len());
        for root in roots {
            held.push((root.to_path_buf(), create_below(home, root, mode).await?));
        }
        Ok(Self {
            home: home.to_path_buf(),
            roots: held,
            binary: binary.to_path_buf(),
            digest,
        })
    }

    pub(super) fn try_clone(&self) -> Result<Self, ExecError> {
        let roots = self
            .roots
            .iter()
            .map(|(path, held)| held.try_clone().map(|held| (path.clone(), held)))
            .collect::<std::io::Result<_>>()
            .map_err(|source| ExecError::io("duplicate a job store directory", source))?;
        Ok(Self {
            home: self.home.clone(),
            roots,
            binary: self.binary.clone(),
            digest: self.digest.clone(),
        })
    }

    fn same_roots(&self) -> Result<(), ExecError> {
        self.roots
            .iter()
            .try_for_each(|(path, held)| same_directory(path, held))
    }

    pub(super) async fn refuse_escapes(&self) -> Result<(), ExecError> {
        let store = self.try_clone()?;
        tokio::task::spawn_blocking(move || {
            store.same_roots()?;
            let roots: Vec<PathBuf> = store.roots.iter().map(|(path, _)| path.clone()).collect();
            escape::refuse_escapes(&roots)
        })
        .await
        .map_err(|error| task_failed(&error))?
    }

    pub(super) async fn confirm(&self) -> Result<(), ExecError> {
        self.same_roots()?;
        let not_verified = || {
            ExecError::Invalid(format!(
                "mise policy: {} is not the verified mise binary",
                self.binary.display()
            ))
        };
        let (parent, name) = self
            .binary
            .parent()
            .zip(self.binary.file_name().and_then(|name| name.to_str()))
            .ok_or_else(not_verified)?;
        let directory = create_below(&self.home, parent, Mode::from_raw_mode(0o755)).await?;
        let file = open_file(&directory, name).ok_or_else(not_verified)?;
        let regular = fstat(&file)
            .is_ok_and(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile);
        if !regular {
            return Err(not_verified());
        }
        let actual = sha256_hex(file, &self.binary).await?;
        if actual.eq_ignore_ascii_case(&self.digest) {
            Ok(())
        } else {
            Err(not_verified())
        }
    }
}
