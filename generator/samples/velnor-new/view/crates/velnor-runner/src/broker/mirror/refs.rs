// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::{CStr, OsStr};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rustix::fs::{AtFlags, CWD, Dir, FileType, Mode, OFlags};
use rustix::io::Errno;

use super::held::Held;
use super::remove_entry;

const MAX_DEPTH: usize = 32;
const MAX_REF_BYTES: u64 = 256;
const MAX_PACKED_BYTES: u64 = 1 << 20;

#[derive(PartialEq, Eq)]
enum Refs {
    Sound,
    Replace,
}

fn symbolic_target(body: &[u8]) -> Option<&[u8]> {
    let line = body.strip_suffix(b"\n").unwrap_or(body);
    line.strip_prefix(b"ref: ")
        .filter(|name| {
            name.strip_prefix(b"refs/")
                .is_some_and(|rest| !rest.is_empty())
        })
        .filter(|name| !name.contains(&b'\n'))
}

fn is_id(body: &[u8]) -> bool {
    let line = body.strip_suffix(b"\n").unwrap_or(body);
    matches!(line.len(), 40 | 64) && line.iter().all(u8::is_ascii_hexdigit)
}

fn is_ref(body: &[u8]) -> bool {
    is_id(body) || symbolic_target(body).is_some()
}

fn read_capped(fd: OwnedFd) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    File::from(fd)
        .take(MAX_REF_BYTES + 1)
        .read_to_end(&mut body)
        .ok()
        .filter(|read| *read as u64 <= MAX_REF_BYTES)?;
    Some(body)
}

enum Loose {
    Body(Vec<u8>),
    Absent,
    Unusable,
}

fn read_loose(mirror: &OwnedFd, name: &[u8]) -> Loose {
    let dir_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let file_flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let parts: Vec<&[u8]> = name.split(|byte| *byte == b'/').collect();
    let Some((last, parents)) = parts.split_last() else {
        return Loose::Unusable;
    };
    if parts.iter().any(|part| matches!(*part, b"" | b"." | b"..")) {
        return Loose::Unusable;
    }
    let mut current = None;
    for part in parents {
        let from = current.as_ref().unwrap_or(mirror);
        match rustix::fs::openat(from, *part, dir_flags, Mode::empty()) {
            Ok(next) => current = Some(next),
            Err(Errno::NOENT) => return Loose::Absent,
            Err(_) => return Loose::Unusable,
        }
    }
    let from = current.as_ref().unwrap_or(mirror);
    match rustix::fs::openat(from, *last, file_flags, Mode::empty()) {
        Ok(fd) => read_capped(fd).map_or(Loose::Unusable, Loose::Body),
        Err(Errno::NOENT) => Loose::Absent,
        Err(_) => Loose::Unusable,
    }
}

fn is_packed(mirror: &OwnedFd, name: &[u8]) -> bool {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let Ok(fd) = rustix::fs::openat(mirror, "packed-refs", flags, Mode::empty()) else {
        return false;
    };
    let mut reader = BufReader::new(File::from(fd).take(MAX_PACKED_BYTES + 1));
    let mut line = Vec::new();
    let mut total = 0;
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return false,
            Ok(read) => total += read as u64,
        }
        if total > MAX_PACKED_BYTES {
            return false;
        }
        let entry = line.strip_suffix(b"\n").unwrap_or(&line);
        let found = entry
            .iter()
            .position(|byte| *byte == b' ')
            .is_some_and(|space| is_id(&entry[..space]) && &entry[space + 1..] == name);
        if found {
            return true;
        }
    }
}

fn resolves(mirror: &OwnedFd, body: &[u8]) -> bool {
    let mut depth = 0;
    let mut body = body.to_vec();
    while let Some(target) = symbolic_target(&body).map(<[u8]>::to_vec) {
        let locked = target
            .split(|byte| *byte == b'/')
            .any(|part| part.ends_with(b".lock"));
        if locked || depth >= MAX_DEPTH {
            return false;
        }
        match read_loose(mirror, &target) {
            Loose::Body(next) => body = next,
            Loose::Absent => return is_packed(mirror, &target),
            Loose::Unusable => return false,
        }
        depth += 1;
    }
    is_id(&body)
}

fn holds_a_ref(root: &OwnedFd, dir: &OwnedFd, name: &CStr) -> bool {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let Ok(fd) = rustix::fs::openat(dir, name, flags, Mode::empty()) else {
        return false;
    };
    read_capped(fd).is_some_and(|body| is_ref(&body) && resolves(root, &body))
}

fn unlink(dir: &OwnedFd, name: &CStr) -> Result<()> {
    match rustix::fs::unlinkat(dir, name, AtFlags::empty()) {
        Ok(()) | Err(Errno::NOENT) => Ok(()),
        Err(error) => Err(error).context("remove a refs entry"),
    }
}

fn remove_tree(path: &Path) -> Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other.with_context(|| format!("remove {}", path.display())),
    }
}

fn tidy_dir(root: &OwnedFd, dir: &OwnedFd, path: &Path, depth: usize) -> Result<Refs> {
    let entries = Dir::read_from(dir).context("read a refs directory")?;
    for entry in entries {
        let entry = entry.context("read a refs entry")?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let locked = name.to_bytes().ends_with(b".lock");
        let kind = rustix::fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)
            .map(|stat| FileType::from_raw_mode(stat.st_mode));
        match kind {
            Ok(FileType::Directory) if locked => {
                remove_tree(&path.join(OsStr::from_bytes(name.to_bytes())))?;
            }
            Ok(FileType::Directory) => {
                if depth >= MAX_DEPTH {
                    return Ok(Refs::Replace);
                }
                let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
                match rustix::fs::openat(dir, name, flags, Mode::empty()) {
                    Ok(child) => {
                        let child_path = path.join(OsStr::from_bytes(name.to_bytes()));
                        if tidy_dir(root, &child, &child_path, depth + 1)? == Refs::Replace {
                            return Ok(Refs::Replace);
                        }
                    }
                    Err(Errno::NOENT) => {}
                    Err(Errno::LOOP | Errno::NOTDIR) => unlink(dir, name)?,
                    Err(error) => return Err(error).context("open a refs directory"),
                }
            }
            Ok(FileType::RegularFile) if !locked && holds_a_ref(root, dir, name) => {}
            Ok(_) => unlink(dir, name)?,
            Err(Errno::NOENT) => {}
            Err(error) => return Err(error).context("inspect a refs entry"),
        }
    }
    Ok(Refs::Sound)
}

fn tidy_blocking(mirror: &Path) -> Result<Refs> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let mirror_fd = rustix::fs::openat(CWD, mirror, flags, Mode::empty())
        .with_context(|| format!("open {}", mirror.display()))?;
    match rustix::fs::openat(&mirror_fd, "refs", flags | OFlags::NOFOLLOW, Mode::empty()) {
        Ok(refs) => tidy_dir(&mirror_fd, &refs, &mirror.join("refs"), 0),
        Err(Errno::NOENT) => Ok(Refs::Sound),
        Err(Errno::LOOP | Errno::NOTDIR) => Ok(Refs::Replace),
        Err(error) => Err(error).context("open the mirror refs directory"),
    }
}

pub(super) async fn tidy(mirror: &Path, held: &Held) -> Result<()> {
    let replace = {
        let mirror: PathBuf = mirror.to_owned();
        held.blocking(move || tidy_blocking(&mirror)).await??
    };
    if replace == Refs::Replace {
        let refs = mirror.join("refs");
        remove_entry(&refs).await?;
        tokio::fs::create_dir(&refs)
            .await
            .with_context(|| format!("create {}", refs.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
