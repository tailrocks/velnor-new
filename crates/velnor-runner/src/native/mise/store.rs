// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, fstat, open, statat};
use rustix::io::Errno;
use uuid::Uuid;

use super::binary::nofollow::{
    create_below, create_below_unlinked, linked, open_below_unlinked, open_file,
};
use super::binary::{PARTIAL_PREFIX, sha256_hex};
use crate::exec::ExecError;

mod escape;

pub(super) struct JobStore {
    home: PathBuf,
    home_fd: OwnedFd,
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

fn same_inode_fd(path: &Path, held: &OwnedFd, opened: &OwnedFd) -> Result<(), ExecError> {
    let stat = |descriptor: &OwnedFd| {
        fstat(descriptor)
            .map(|stat| (stat.st_dev, stat.st_ino))
            .map_err(|error| ExecError::io(format!("stat {}", path.display()), error.into()))
    };
    if stat(held)? == stat(opened)? {
        Ok(())
    } else {
        Err(linked(path))
    }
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
    same_inode_fd(path, held, &opened)?;
    Ok(opened)
}

fn is_partial(name: &[u8]) -> bool {
    name.strip_prefix(PARTIAL_PREFIX.as_bytes())
        .and_then(|suffix| std::str::from_utf8(suffix).ok())
        .is_some_and(|suffix| Uuid::parse_str(suffix).is_ok())
}

fn only_binary(directory: &OwnedFd, parent: &Path, binary: &str) -> Result<(), ExecError> {
    let unreadable =
        |errno: Errno| ExecError::io(format!("read {}", parent.display()), errno.into());
    for entry in Dir::read_from(directory).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let name = entry.file_name().to_bytes();
        if matches!(name, b"." | b"..") || name == binary.as_bytes() {
            continue;
        }
        let stat =
            statat(directory, entry.file_name(), AtFlags::SYMLINK_NOFOLLOW).map_err(unreadable)?;
        let kind = FileType::from_raw_mode(stat.st_mode);
        let allowed_partial = kind == FileType::RegularFile && is_partial(name);
        let dangerous = matches!(kind, FileType::Symlink)
            || (kind == FileType::RegularFile && stat.st_mode & 0o111 != 0);
        if !allowed_partial && dangerous {
            return Err(ExecError::Invalid(format!(
                "mise policy: {} holds {} next to the verified mise binary; refusing to run mise with it on the PATH",
                parent.display(),
                String::from_utf8_lossy(name)
            )));
        }
    }
    Ok(())
}

async fn canonical_verified(path: &Path, held: &OwnedFd) -> Result<PathBuf, ExecError> {
    let canon = tokio::fs::canonicalize(path)
        .await
        .map_err(|source| ExecError::io(format!("resolve {}", path.display()), source))?;
    let dup = held
        .try_clone()
        .map_err(|source| ExecError::io(format!("duplicate {}", path.display()), source))?;
    let checked = canon.clone();
    tokio::task::spawn_blocking(move || same_directory(&checked, &dup).map(|_| ()))
        .await
        .map_err(|error| task_failed(&error))??;
    Ok(canon)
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
        let home_path = home.to_path_buf();
        let home_fd =
            tokio::task::spawn_blocking(move || open_below_unlinked(&home_path, &home_path))
                .await
                .map_err(|error| task_failed(&error))??;
        let mut held = Vec::with_capacity(roots.len());
        let mut canonical = Vec::with_capacity(roots.len() + 1);
        for root in roots {
            let fd = create_below_unlinked(home, root, mode).await?;
            canonical.push(canonical_verified(root, &fd).await?);
            held.push((root.to_path_buf(), fd));
        }
        let temp = shims.parent().unwrap_or(shims);
        let shims_fd = create_below(temp, shims, mode).await?;
        canonical.push(canonical_verified(shims, &shims_fd).await?);
        let store = Self {
            home: home.to_path_buf(),
            home_fd,
            roots: held,
            shims: (shims.to_path_buf(), shims_fd),
            canonical,
            binary: binary.to_path_buf(),
            digest,
        };
        let check = store.try_clone()?;
        tokio::task::spawn_blocking(move || check.same_roots().map(|_| ()))
            .await
            .map_err(|error| task_failed(&error))??;
        Ok(store)
    }

    fn try_clone(&self) -> Result<Self, ExecError> {
        let home_fd = self
            .home_fd
            .try_clone()
            .map_err(|source| ExecError::io("duplicate the job home directory", source))?;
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
            home_fd,
            roots,
            shims: (self.shims.0.clone(), shims),
            canonical: self.canonical.clone(),
            binary: self.binary.clone(),
            digest: self.digest.clone(),
        })
    }

    fn same_roots(&self) -> Result<Vec<OwnedFd>, ExecError> {
        let _ = same_directory(&self.home, &self.home_fd)?;
        let mut opened = Vec::with_capacity(self.roots.len() + 1);
        for (path, held) in &self.roots {
            let dir = open_below_unlinked(&self.home, path)?;
            same_inode_fd(path, held, &dir)?;
            opened.push(dir);
        }
        opened.push(same_directory(&self.shims.0, &self.shims.1)?);
        Ok(opened)
    }

    pub(super) async fn refuse_escapes(&self) -> Result<(), ExecError> {
        let store = self.try_clone()?;
        let cancelled = Arc::new(AtomicBool::new(false));
        let _guard = CancelOnDrop(Arc::clone(&cancelled));
        tokio::task::spawn_blocking(move || {
            let (roots, descriptors, canonical) = {
                let descriptors = store.same_roots()?;
                let mut roots: Vec<PathBuf> =
                    store.roots.iter().map(|(path, _)| path.clone()).collect();
                roots.push(store.shims.0.clone());
                (roots, descriptors, store.canonical)
            };
            escape::refuse_escapes(&roots, &descriptors, &canonical, &cancelled)
        })
        .await
        .map_err(|error| task_failed(&error))?
    }

    pub(super) async fn confirm(&self) -> Result<(), ExecError> {
        let store = self.try_clone()?;
        let file = tokio::task::spawn_blocking(move || store.open_verified_binary())
            .await
            .map_err(|error| task_failed(&error))??;
        let actual = sha256_hex(file, &self.binary).await?;
        if actual.eq_ignore_ascii_case(&self.digest) {
            Ok(())
        } else {
            Err(ExecError::Invalid(format!(
                "mise policy: {} is not the verified mise binary",
                self.binary.display()
            )))
        }
    }

    fn open_verified_binary(&self) -> Result<std::fs::File, ExecError> {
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
        let directory = open_below_unlinked(&self.home, parent)?;
        only_binary(&directory, parent, name)?;
        let file = match open_file(&directory, name) {
            Ok(file) => file,
            Err(Errno::NOENT | Errno::LOOP | Errno::NOTDIR) => return Err(not_verified()),
            Err(errno) => {
                return Err(ExecError::io(
                    format!("open {}", self.binary.display()),
                    errno.into(),
                ));
            }
        };
        let stat = fstat(&file).map_err(|errno| {
            ExecError::io(format!("stat {}", self.binary.display()), errno.into())
        })?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
            return Err(not_verified());
        }
        Ok(file)
    }
}
