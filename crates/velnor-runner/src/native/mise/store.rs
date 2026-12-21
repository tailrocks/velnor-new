// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, fstat, open, statat};
use rustix::io::Errno;

use super::binary::nofollow::{create_below, create_below_unlinked, linked, open_file};
use super::binary::{PARTIAL_PREFIX, sha256_hex};
use crate::exec::ExecError;

mod escape;

pub(super) struct JobStore {
    home: PathBuf,
    roots: Vec<(PathBuf, OwnedFd)>,
    shims: (PathBuf, OwnedFd),
    canonical: Vec<PathBuf>,
    binary: PathBuf,
    digest: String,
}

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn task_failed(error: &tokio::task::JoinError) -> ExecError {
    ExecError::Invalid(format!("mise job store check task: {error}"))
}

fn same_directory(path: &Path, held: &OwnedFd) -> Result<OwnedFd, ExecError> {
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
        Ok(opened)
    } else {
        Err(linked(path))
    }
}

fn runnable(directory: &OwnedFd, name: &std::ffi::CStr) -> Result<bool, Errno> {
    let stat = statat(directory, name, AtFlags::SYMLINK_NOFOLLOW)?;
    Ok(match FileType::from_raw_mode(stat.st_mode) {
        FileType::Symlink => true,
        FileType::RegularFile => stat.st_mode & 0o111 != 0,
        _ => false,
    })
}

fn only_binary(directory: &OwnedFd, parent: &Path, binary: &str) -> Result<(), ExecError> {
    let unreadable =
        |errno: Errno| ExecError::io(format!("read {}", parent.display()), errno.into());
    for entry in Dir::read_from(directory).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let name = entry.file_name().to_bytes();
        let expected = matches!(name, b"." | b"..")
            || name == binary.as_bytes()
            || name.starts_with(PARTIAL_PREFIX.as_bytes());
        if !expected && runnable(directory, entry.file_name()).map_err(unreadable)? {
            return Err(ExecError::Invalid(format!(
                "mise policy: {} holds {} next to the verified mise binary; refusing to run mise with it on the PATH",
                parent.display(),
                String::from_utf8_lossy(name)
            )));
        }
    }
    Ok(())
}

impl JobStore {
    pub(super) async fn create(
        home: &Path,
        roots: [&Path; 3],
        shims: &Path,
        binary: &Path,
        digest: String,
    ) -> Result<Self, ExecError> {
        let mode = Mode::from_raw_mode(0o755);
        let mut held = Vec::with_capacity(roots.len());
        let mut canonical = Vec::with_capacity(roots.len());
        for root in roots {
            held.push((
                root.to_path_buf(),
                create_below_unlinked(home, root, mode).await?,
            ));
            canonical.push(
                tokio::fs::canonicalize(root).await.map_err(|source| {
                    ExecError::io(format!("resolve {}", root.display()), source)
                })?,
            );
        }
        let temp = shims.parent().unwrap_or(shims);
        let store = Self {
            home: home.to_path_buf(),
            roots: held,
            shims: (shims.to_path_buf(), create_below(temp, shims, mode).await?),
            canonical,
            binary: binary.to_path_buf(),
            digest,
        };
        let _ = store.same_roots()?;
        Ok(store)
    }

    fn try_clone(&self) -> Result<Self, ExecError> {
        let roots = self
            .roots
            .iter()
            .map(|(path, held)| held.try_clone().map(|held| (path.clone(), held)))
            .collect::<std::io::Result<_>>()
            .map_err(|source| ExecError::io("duplicate a job store directory", source))?;
        let shims = self
            .shims
            .1
            .try_clone()
            .map_err(|source| ExecError::io("duplicate the mise shims directory", source))?;
        Ok(Self {
            home: self.home.clone(),
            roots,
            shims: (self.shims.0.clone(), shims),
            canonical: self.canonical.clone(),
            binary: self.binary.clone(),
            digest: self.digest.clone(),
        })
    }

    fn same_roots(&self) -> Result<Vec<OwnedFd>, ExecError> {
        let mut opened = Vec::with_capacity(self.roots.len());
        for (path, held) in &self.roots {
            opened.push(same_directory(path, held)?);
        }
        let _ = same_directory(&self.shims.0, &self.shims.1)?;
        Ok(opened)
    }

    pub(super) async fn refuse_escapes(&self) -> Result<(), ExecError> {
        let store = self.try_clone()?;
        let cancelled = Arc::new(AtomicBool::new(false));
        let _guard = CancelOnDrop(Arc::clone(&cancelled));
        tokio::task::spawn_blocking(move || {
            let descriptors = store.same_roots()?;
            let roots: Vec<PathBuf> = store.roots.iter().map(|(path, _)| path.clone()).collect();
            escape::refuse_escapes(&roots, &descriptors, &store.canonical, &cancelled)
        })
        .await
        .map_err(|error| task_failed(&error))?
    }

    pub(super) async fn confirm(&self) -> Result<(), ExecError> {
        let _ = self.same_roots()?;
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
        let directory =
            create_below_unlinked(&self.home, parent, Mode::from_raw_mode(0o755)).await?;
        only_binary(&directory, parent, name)?;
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
