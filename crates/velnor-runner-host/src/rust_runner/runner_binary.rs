// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::Path;
use std::time::Duration;

use rustix::fs::{FileType, Mode, OFlags, Stat, fstat, lstat};
use rustix::io::Errno;
use rustix::process::geteuid;
use sha2::{Digest, Sha256};

use super::machine::failure;
use super::store::require_no_acl;
use crate::digest_hex::lowercase_hex;
use crate::error::{HostError, RustRunnerFailure};

#[derive(Debug)]
pub(super) struct Snapshot {
    pub(super) file: File,
    pub(super) digest: String,
}

pub(super) fn open(path: &Path, lister: &Path, deadline: Duration) -> Result<File, HostError> {
    let descriptor = rustix::fs::open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|error| {
        failure(if error == Errno::LOOP {
            RustRunnerFailure::BinaryUnsafe
        } else {
            RustRunnerFailure::BinaryMissing
        })
    })?;
    let file = File::from(descriptor);
    verify(&file, path, lister, deadline)?;
    Ok(file)
}

fn verify(file: &File, path: &Path, lister: &Path, deadline: Duration) -> Result<(), HostError> {
    let stat = fstat(file).map_err(|_| failure(RustRunnerFailure::HostStore))?;
    let mode = Mode::from_raw_mode(stat.st_mode);
    let safe = FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile
        && stat.st_uid == geteuid().as_raw()
        && !mode.intersects(Mode::WGRP | Mode::WOTH)
        && mode.contains(Mode::XUSR);
    if !safe {
        return Err(failure(RustRunnerFailure::BinaryUnsafe));
    }
    require_named(&stat, path)?;
    require_no_acl(lister, path, RustRunnerFailure::BinaryUnsafe, deadline)?;
    require_named(&stat, path)
}

fn require_named(held: &Stat, path: &Path) -> Result<(), HostError> {
    let named = lstat(path).map_err(|_| failure(RustRunnerFailure::BinaryUnsafe))?;
    if (held.st_dev, held.st_ino) == (named.st_dev, named.st_ino) {
        Ok(())
    } else {
        Err(failure(RustRunnerFailure::BinaryUnsafe))
    }
}

pub(super) fn digest(path: &Path, lister: &Path, deadline: Duration) -> Result<String, HostError> {
    let mut file = open(path, lister, deadline)?;
    let digest = hash_into(&mut file, None)?;
    verify(&file, path, lister, deadline)?;
    Ok(digest)
}

pub(super) fn snapshot(
    path: &Path,
    lister: &Path,
    deadline: Duration,
    scratch: &Path,
) -> Result<Snapshot, HostError> {
    let mut source = open(path, lister, deadline)?;
    let mut file =
        tempfile::tempfile_in(scratch).map_err(|_| failure(RustRunnerFailure::HostStore))?;
    let digest = hash_into(&mut source, Some(&mut file))?;
    verify(&source, path, lister, deadline)?;
    file.rewind()
        .map_err(|_| failure(RustRunnerFailure::HostStore))?;
    Ok(Snapshot { file, digest })
}

fn hash_into(source: &mut File, mut sink: Option<&mut File>) -> Result<String, HostError> {
    let stored = || failure(RustRunnerFailure::HostStore);
    source.rewind().map_err(|_| stored())?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = source.read(&mut buffer).map_err(|_| stored())?;
        if read == 0 {
            return Ok(lowercase_hex(&hasher.finalize()));
        }
        hasher.update(&buffer[..read]);
        if let Some(sink) = sink.as_deref_mut() {
            sink.write_all(&buffer[..read]).map_err(|_| stored())?;
        }
    }
}
