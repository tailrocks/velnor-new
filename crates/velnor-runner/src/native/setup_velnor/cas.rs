// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Read as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use rustix::fs::{AtFlags, FileType, OFlags, fstat, openat, statat};
use rustix::io::Errno;
use sha2::{Digest as _, Sha256};

use super::inputs::is_digest;
use crate::exec::ExecError;

const TOOLS: &str = "tools";
const TOOLS_DIR: &str = "velnor-ci";
const BINARY: &str = "velnor-ci";
const READY: &str = ".ready";
const ARCHIVE: &str = "archive.sha256";

struct Trust {
    owner: u32,
    anchor: PathBuf,
}

#[cfg(feature = "test-support")]
fn declared_trust() -> Option<Trust> {
    let declared = std::env::var("VELNOR_TEST_STORE_TRUST").ok()?;
    let (owner, anchor) = declared.split_once(':')?;
    Some(Trust {
        owner: owner.parse().ok()?,
        anchor: PathBuf::from(anchor),
    })
}

#[cfg(not(feature = "test-support"))]
fn declared_trust() -> Option<Trust> {
    None
}

fn trust() -> Trust {
    declared_trust().unwrap_or_else(|| Trust {
        owner: 0,
        anchor: PathBuf::from("/"),
    })
}

fn directory_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

fn check_trusted(path: &Path, trust: &Trust) -> Result<(), ExecError> {
    if !path.starts_with(&trust.anchor) {
        return Ok(());
    }
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|source| ExecError::Invalid(format!("stat {}: {source}", path.display())))?;
    if metadata.uid() != trust.owner {
        return Err(ExecError::Invalid(format!(
            "setup-velnor: {} is owned by uid {}; the tools store must be owned by uid {}",
            path.display(),
            metadata.uid(),
            trust.owner
        )));
    }
    if metadata.mode() & 0o022 != 0 {
        return Err(ExecError::Invalid(format!(
            "setup-velnor: {} is writable by its group or others",
            path.display()
        )));
    }
    Ok(())
}

fn verify_ancestors(cas_dir: &Path, trust: &Trust) -> Result<(), ExecError> {
    let mut walked = PathBuf::new();
    for component in cas_dir.components() {
        walked.push(component);
        check_trusted(&walked, trust)?;
    }
    Ok(())
}

pub(super) fn cas_dir(root: &Path, digest: &str) -> PathBuf {
    root.join(TOOLS).join(TOOLS_DIR).join(digest)
}

fn read_marker(dir_fd: &rustix::fd::OwnedFd, name: &str) -> Option<String> {
    let fd = openat(
        dir_fd,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
    )
    .ok()?;
    let mut text = String::new();
    std::fs::File::from(fd)
        .take(80)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

fn binary_digest(dir_fd: &rustix::fd::OwnedFd) -> Option<String> {
    let fd = openat(
        dir_fd,
        BINARY,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
    )
    .ok()?;
    let mut file = std::fs::File::from(fd);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let mut out = String::with_capacity(64);
    for byte in hasher.finalize() {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    Some(out)
}

fn markers_match(dir_fd: &rustix::fd::OwnedFd, digest: &str) -> bool {
    let archive_ok = read_marker(dir_fd, ARCHIVE).is_some_and(|text| text.trim() == digest);
    let Some(actual) = binary_digest(dir_fd) else {
        return false;
    };
    let ready_ok = read_marker(dir_fd, READY)
        .is_some_and(|text| is_digest(text.trim()) && text.trim() == actual);
    archive_ok && ready_ok
}

pub(super) fn ready(root: &Path, digest: &str) -> Result<Option<PathBuf>, ExecError> {
    if !is_digest(digest) {
        return Ok(None);
    }
    let dir = cas_dir(root, digest);
    let trust = trust();
    let metadata = match std::fs::symlink_metadata(&dir) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(ExecError::Invalid(format!(
                "stat {}: {source}",
                dir.display()
            )));
        }
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(ExecError::Invalid(format!(
            "setup-velnor: {} is not a directory",
            dir.display()
        )));
    }
    verify_ancestors(&dir, &trust)?;
    let dir_fd = openat(
        rustix::fs::CWD,
        &dir,
        directory_flags(),
        rustix::fs::Mode::empty(),
    )
    .map_err(|error| map_open(error, &dir))?;
    let binary_ok = match statat(&dir_fd, BINARY, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stats) => {
            FileType::from_raw_mode(stats.st_mode) == FileType::RegularFile
                && stats.st_mode & 0o022 == 0
                && stats.st_mode & 0o111 != 0
                && stats.st_uid == trust.owner
        }
        Err(_) => false,
    };
    let ready_ok = statat(&dir_fd, READY, AtFlags::SYMLINK_NOFOLLOW)
        .is_ok_and(|stats| FileType::from_raw_mode(stats.st_mode) == FileType::RegularFile);
    if !binary_ok || !ready_ok || !markers_match(&dir_fd, digest) {
        return Ok(None);
    }
    Ok(Some(dir))
}

fn map_open(error: Errno, path: &Path) -> ExecError {
    if error == Errno::LOOP || error == Errno::NOTDIR {
        return ExecError::Invalid(format!(
            "setup-velnor: {} is reached through a link or is not a directory",
            path.display()
        ));
    }
    ExecError::Invalid(format!("open {}: {error}", path.display()))
}

pub(super) fn verify_binary(path: &Path) -> Result<(), ExecError> {
    let fd = openat(
        rustix::fs::CWD,
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
    )
    .map_err(|error| ExecError::Invalid(format!("open {}: {error}", path.display())))?;
    let stats = fstat(&fd)
        .map_err(|error| ExecError::Invalid(format!("stat {}: {error}", path.display())))?;
    if FileType::from_raw_mode(stats.st_mode) != FileType::RegularFile {
        return Err(ExecError::Invalid(format!(
            "setup-velnor: {} is not a regular file",
            path.display()
        )));
    }
    Ok(())
}
