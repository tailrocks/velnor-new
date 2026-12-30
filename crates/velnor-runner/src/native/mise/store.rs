// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::fd::OwnedFd;
#[cfg(target_os = "linux")]
use std::os::fd::{AsFd, BorrowedFd};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, fstat, open, statat};
use rustix::io::Errno;

#[cfg(not(target_os = "linux"))]
use super::binary::nofollow::open_file;
use super::binary::nofollow::{
    create_below_at, create_below_unlinked, linked, open_below_unlinked,
};
use super::binary::sha256_hex;
use crate::exec::{ExecError, JobCancel};
use crate::job_path::PinnedTemp;

mod escape;

pub(super) struct JobStore {
    home: PathBuf,
    home_fd: OwnedFd,
    roots: Vec<(PathBuf, OwnedFd)>,
    shims: (PathBuf, OwnedFd),
    canonical: Vec<PathBuf>,
    binary: PathBuf,
    canonical_binary: PathBuf,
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
        let allowed = kind == FileType::RegularFile && stat.st_mode & 0o111 == 0;
        if !allowed {
            return Err(ExecError::Invalid(format!(
                "mise policy: {} holds {} next to the verified mise binary; refusing to run mise with it on the PATH",
                parent.display(),
                String::from_utf8_lossy(name)
            )));
        }
    }
    Ok(())
}

async fn verify_same_directory(path: PathBuf, held: &OwnedFd) -> Result<(), ExecError> {
    let dup = held
        .try_clone()
        .map_err(|source| ExecError::io(format!("duplicate {}", path.display()), source))?;
    tokio::task::spawn_blocking(move || same_directory(&path, &dup).map(|_| ()))
        .await
        .map_err(|error| task_failed(&error))?
}

fn strip_home<'a>(home: &Path, path: &'a Path) -> Result<&'a Path, ExecError> {
    path.strip_prefix(home).map_err(|_| {
        ExecError::Invalid(format!(
            "mise policy: {} is outside {}",
            path.display(),
            home.display()
        ))
    })
}

impl JobStore {
    pub(super) async fn create(
        home: &Path,
        roots: [&Path; 3],
        temp: &PinnedTemp,
        binary: &Path,
        digest: String,
    ) -> Result<Self, ExecError> {
        let mode = Mode::from_raw_mode(0o755);
        let home_path = home.to_path_buf();
        let home_fd =
            tokio::task::spawn_blocking(move || open_below_unlinked(&home_path, &home_path))
                .await
                .map_err(|error| task_failed(&error))??;
        let canonical_home = tokio::fs::canonicalize(home)
            .await
            .map_err(|source| ExecError::io(format!("resolve {}", home.display()), source))?;
        verify_same_directory(canonical_home.clone(), &home_fd).await?;
        let mut held = Vec::with_capacity(roots.len());
        let mut canonical = Vec::with_capacity(roots.len());
        for root in roots {
            let fd = create_below_unlinked(home, root, mode).await?;
            let canon = canonical_home.join(strip_home(home, root)?);
            verify_same_directory(canon.clone(), &fd).await?;
            canonical.push(canon);
            held.push((root.to_path_buf(), fd));
        }
        let canonical_binary = canonical_home.join(strip_home(home, binary)?);
        let shims = shims_dir(temp);
        let shims_fd = create_shims_fd(temp)?;
        let store = Self {
            home: home.to_path_buf(),
            home_fd,
            roots: held,
            shims: (shims, shims_fd),
            canonical,
            binary: binary.to_path_buf(),
            canonical_binary,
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
            canonical_binary: self.canonical_binary.clone(),
            digest: self.digest.clone(),
        })
    }

    fn same_roots(&self) -> Result<(Vec<OwnedFd>, OwnedFd), ExecError> {
        let _ = same_directory(&self.home, &self.home_fd)?;
        let mut opened = Vec::with_capacity(self.roots.len());
        for (path, held) in &self.roots {
            let dir = open_below_unlinked(&self.home, path)?;
            same_inode_fd(path, held, &dir)?;
            opened.push(dir);
        }
        let shims = same_directory(&self.shims.0, &self.shims.1)?;
        Ok((opened, shims))
    }

    #[cfg(target_os = "linux")]
    pub(super) fn write_roots(&self) -> &[PathBuf] {
        &self.canonical
    }

    pub(super) async fn refuse_escapes(&self, cancel: Option<&JobCancel>) -> Result<(), ExecError> {
        let store = self.try_clone()?;
        let cancelled = Arc::new(AtomicBool::new(false));
        let _guard = CancelOnDrop(Arc::clone(&cancelled));
        let worker_cancelled = Arc::clone(&cancelled);
        let task = tokio::task::spawn_blocking(move || {
            #[cfg(feature = "test-support")]
            stall_scan(&worker_cancelled)?;
            let (roots, descriptors, canonical, shims_path, shims_fd, allowed_binaries) = {
                let (descriptors, shims_fd) = store.same_roots()?;
                let roots: Vec<PathBuf> =
                    store.roots.iter().map(|(path, _)| path.clone()).collect();
                let allowed_binaries = vec![store.binary, store.canonical_binary];
                (
                    roots,
                    descriptors,
                    store.canonical,
                    store.shims.0,
                    shims_fd,
                    allowed_binaries,
                )
            };
            escape::refuse_escapes(&roots, &descriptors, &canonical, &worker_cancelled)?;
            escape::refuse_shims_escapes(
                &shims_path,
                &shims_fd,
                &allowed_binaries,
                &worker_cancelled,
            )
        });
        scan_result(task, cancel, &cancelled).await
    }

    pub(super) async fn confirm(&self) -> Result<VerifiedBinary, ExecError> {
        let store = self.try_clone()?;
        let verified = tokio::task::spawn_blocking(move || store.open_verified_binary())
            .await
            .map_err(|error| task_failed(&error))??;
        let hashing = verified.file.try_clone().map_err(|source| {
            ExecError::io(format!("duplicate {}", self.binary.display()), source)
        })?;
        let actual = sha256_hex(hashing, &self.binary).await?;
        if actual.eq_ignore_ascii_case(&self.digest) {
            Ok(verified)
        } else {
            Err(ExecError::Invalid(format!(
                "mise policy: {} is not the verified mise binary",
                self.binary.display()
            )))
        }
    }

    fn open_verified_binary(&self) -> Result<VerifiedBinary, ExecError> {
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
        let opened = {
            #[cfg(target_os = "linux")]
            {
                super::binary::nofollow::open_exec_file(&directory, name)
            }
            #[cfg(not(target_os = "linux"))]
            {
                open_file(&directory, name)
            }
        };
        let file = match opened {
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
        Ok(VerifiedBinary {
            file,
            _directory: directory,
        })
    }
}

pub(super) struct VerifiedBinary {
    file: std::fs::File,
    _directory: OwnedFd,
}

impl VerifiedBinary {
    #[cfg(target_os = "linux")]
    pub(super) fn fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

pub(super) fn shims_dir(temp: &PinnedTemp) -> PathBuf {
    temp.control_shown().join("mise-shims")
}

fn create_shims_fd(temp: &PinnedTemp) -> Result<OwnedFd, ExecError> {
    create_below_at(
        temp.control_dir(),
        temp.control_shown(),
        Path::new("mise-shims"),
        Mode::from_raw_mode(0o755),
    )
}

pub(super) fn create_shims(temp: &PinnedTemp) -> Result<(), ExecError> {
    create_shims_fd(temp).map(drop)
}

pub(super) async fn validate_shims(
    path: &Path,
    allowed: Vec<PathBuf>,
    cancel: Option<&JobCancel>,
) -> Result<(), ExecError> {
    let path = path.to_path_buf();
    let cancelled = Arc::new(AtomicBool::new(false));
    let _guard = CancelOnDrop(Arc::clone(&cancelled));
    let worker_cancelled = Arc::clone(&cancelled);
    let task = tokio::task::spawn_blocking(move || {
        #[cfg(feature = "test-support")]
        stall_scan(&worker_cancelled)?;
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let descriptor = match open(&path, flags, Mode::empty()) {
            Ok(descriptor) => descriptor,
            Err(Errno::LOOP | Errno::NOTDIR | Errno::NOENT) => return Err(linked(&path)),
            Err(error) => {
                return Err(ExecError::io(
                    format!("open {}", path.display()),
                    error.into(),
                ));
            }
        };
        escape::refuse_shims_escapes(&path, &descriptor, &allowed, &worker_cancelled)
    });
    scan_result(task, cancel, &cancelled).await
}

async fn scan_result(
    task: tokio::task::JoinHandle<Result<(), ExecError>>,
    cancel: Option<&JobCancel>,
    cancelled: &AtomicBool,
) -> Result<(), ExecError> {
    match cancel {
        Some(cancel) => tokio::select! {
            biased;
            () = cancel.cancelled() => {
                cancelled.store(true, Ordering::Relaxed);
                Err(ExecError::Cancelled)
            }
            result = task => result.map_err(|error| task_failed(&error))?,
        },
        None => task.await.map_err(|error| task_failed(&error))?,
    }
}

#[cfg(feature = "test-support")]
fn stall_scan(cancelled: &AtomicBool) -> Result<(), ExecError> {
    let Some(marker) = std::env::var_os("VELNOR_TEST_MISE_SCAN_STALL") else {
        return Ok(());
    };
    let marker = PathBuf::from(marker);
    std::fs::write(&marker, b"")
        .map_err(|source| ExecError::io(format!("write {}", marker.display()), source))?;
    while !cancelled.load(Ordering::Relaxed) && marker.exists() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Ok(())
}
