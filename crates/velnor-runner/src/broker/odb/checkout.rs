// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::io::Read as _;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;

mod gitmeta;
mod sparse;

use gitmeta::{config_safe, hooks_clean};

use super::pack::Packs;
use super::{
    MAX_PATH_BYTES, MAX_TREE_DEPTH, OBJECT_BUDGET, REGULAR_FILE, SYMLINK, TREE_MODE, read_object_in,
};

const STAGE_MASK: u16 = 0x3000;
const EXTENDED: u16 = 0x4000;
const SKIP_WORKTREE: u16 = 0x4000;

struct CommitFile {
    path: Vec<u8>,
    mode: u32,
    oid: [u8; 20],
}

struct IndexEntry {
    path: Vec<u8>,
    mode: u32,
    oid: [u8; 20],
    skip: bool,
}

fn be_u16(bytes: &[u8], at: usize) -> Option<u16> {
    let slice: [u8; 2] = bytes.get(at..at + 2)?.try_into().ok()?;
    Some(u16::from_be_bytes(slice))
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let slice: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(slice))
}

fn join_path(prefix: &[u8], name: &[u8]) -> Option<Vec<u8>> {
    if matches!(name, b"." | b"..") || name.is_empty() {
        return None;
    }
    let mut path = Vec::with_capacity(prefix.len() + usize::from(!prefix.is_empty()) + name.len());
    path.extend_from_slice(prefix);
    if !prefix.is_empty() {
        path.push(b'/');
    }
    path.extend_from_slice(name);
    (path.len() <= MAX_PATH_BYTES).then_some(path)
}

fn commit_files(mirror: &Path, sha: &str, packs: &Packs) -> Option<Vec<CommitFile>> {
    let commit = read_object_in(mirror, sha, packs)?;
    if commit.kind != "commit" {
        return None;
    }
    let tree = super::commit_tree(&commit.body)?;
    let mut out = Vec::new();
    let mut stack = vec![(Vec::new(), tree, 0_usize)];
    let mut budget = OBJECT_BUDGET;
    let mut blobs = BTreeSet::new();
    while let Some((prefix, tree_hex, depth)) = stack.pop() {
        if depth > MAX_TREE_DEPTH || budget == 0 {
            return None;
        }
        budget -= 1;
        let object = read_object_in(mirror, &tree_hex, packs)?;
        if object.kind != "tree" {
            return None;
        }
        let entries = super::parse_tree(&object.body)?;
        for entry in entries {
            if budget == 0 {
                return None;
            }
            budget -= 1;
            let path = join_path(&prefix, &entry.name)?;
            if entry.mode == TREE_MODE {
                stack.push((path, super::hex_of(&entry.oid), depth + 1));
            } else if matches!(entry.mode, REGULAR_FILE | 0o100_755 | SYMLINK) {
                if blobs.insert(entry.oid) {
                    let blob = read_object_in(mirror, &super::hex_of(&entry.oid), packs)?;
                    if blob.kind != "blob" {
                        return None;
                    }
                }
                out.push(CommitFile {
                    path,
                    mode: entry.mode,
                    oid: entry.oid,
                });
            } else {
                return None;
            }
        }
    }
    Some(out)
}

fn parse_index(bytes: &[u8]) -> Option<Vec<IndexEntry>> {
    if bytes.len() < 32 || bytes.get(..4)? != b"DIRC" {
        return None;
    }
    let version = be_u32(bytes, 4)?;
    if !matches!(version, 2 | 3) {
        return None;
    }
    let count = usize::try_from(be_u32(bytes, 8)?).ok()?;
    let body_end = bytes.len().checked_sub(20)?;
    let checksum = sha1_smol::Sha1::from(&bytes[..body_end]).digest().bytes();
    if checksum.as_slice() != bytes.get(body_end..)? {
        return None;
    }
    let mut at = 12_usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if at.checked_add(62)? > body_end {
            return None;
        }
        let mode = be_u32(bytes, at.checked_add(24)?)?;
        let oid: [u8; 20] = bytes.get(at + 40..at + 60)?.try_into().ok()?;
        let flags = be_u16(bytes, at.checked_add(60)?)?;
        if flags & STAGE_MASK != 0 {
            return None;
        }
        let mut cursor = at.checked_add(62)?;
        let skip = if flags & EXTENDED != 0 {
            if version < 3 {
                return None;
            }
            let extended = be_u16(bytes, cursor)?;
            cursor = cursor.checked_add(2)?;
            extended & SKIP_WORKTREE != 0
        } else {
            false
        };
        let end = bytes
            .get(cursor..body_end)?
            .iter()
            .position(|byte| *byte == 0)?
            + cursor;
        let path = bytes.get(cursor..end)?.to_vec();
        if path.is_empty() {
            return None;
        }
        let entry_len = end.checked_add(1)?.checked_sub(at)?;
        let padded = entry_len.checked_add((8 - entry_len % 8) % 8)?;
        at = at.checked_add(padded)?;
        if at > body_end {
            return None;
        }
        out.push(IndexEntry {
            path,
            mode,
            oid,
            skip,
        });
    }
    Some(out)
}

fn matches_blob(path: &Path, length: u64, expected: &[u8; 20]) -> bool {
    let Ok(mut file) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
    else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    if !meta.is_file() || meta.len() != length {
        return false;
    }
    let mut hasher = sha1_smol::Sha1::new();
    hasher.update(format!("blob {length}\0").as_bytes());
    let mut seen = 0_u64;
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let Ok(read) = file.read(&mut buffer) else {
            return false;
        };
        if read == 0 {
            break;
        }
        seen += u64::try_from(read).unwrap_or(u64::MAX);
        if seen > length {
            return false;
        }
        hasher.update(&buffer[..read]);
    }
    seen == length && hasher.digest().bytes().as_slice() == expected
}

fn matches_bytes(bytes: &[u8], expected: &[u8; 20]) -> bool {
    let mut hasher = sha1_smol::Sha1::new();
    hasher.update(format!("blob {}\0", bytes.len()).as_bytes());
    hasher.update(bytes);
    hasher.digest().bytes().as_slice() == expected
}

fn actual_entries(
    workspace: &Path,
    present: &BTreeMap<Vec<u8>, &IndexEntry>,
    directories: &BTreeSet<Vec<u8>>,
) -> bool {
    let mut stack: Vec<(Vec<u8>, std::path::PathBuf)> = vec![(Vec::new(), workspace.to_path_buf())];
    let mut seen_paths = BTreeSet::new();
    let mut budget = OBJECT_BUDGET;
    while let Some((prefix, directory)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            return false;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                return false;
            };
            if budget == 0 {
                return false;
            }
            budget -= 1;
            let name = entry.file_name();
            let name_bytes = name.as_bytes().to_vec();
            if prefix.is_empty() && name_bytes == b".git" {
                continue;
            }
            let Some(relative) = join_path(&prefix, &name_bytes) else {
                return false;
            };
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                return false;
            };
            if meta.is_dir() && !meta.file_type().is_symlink() {
                if !directories.contains(&relative) {
                    return false;
                }
                stack.push((relative, entry.path()));
            } else if meta.is_file() || meta.file_type().is_symlink() {
                if !present.contains_key(&relative) || !seen_paths.insert(relative) {
                    return false;
                }
            } else {
                return false;
            }
        }
    }
    present.len() == seen_paths.len()
}

fn git_ready(git: &Path, sha: &str, remote: &str, mirror: &Path) -> Option<Vec<u8>> {
    if !hooks_clean(git) || !config_safe(git, remote) || !gitmeta::contents_clean(git, mirror) {
        return None;
    }
    let head_path = git.join("HEAD");
    if !std::fs::symlink_metadata(&head_path)
        .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
        || !std::fs::read_to_string(&head_path).is_ok_and(|head| head.trim() == sha)
    {
        return None;
    }
    let index_path = git.join("index");
    if !std::fs::symlink_metadata(&index_path)
        .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
    {
        return None;
    }
    std::fs::read(&index_path).ok()
}

fn check_file(directory: &Path, file: &CommitFile, entry: &IndexEntry, skip: bool) -> Option<bool> {
    if entry.mode != file.mode || entry.oid != file.oid || entry.skip != skip {
        return None;
    }
    let path = directory.join(OsStr::from_bytes(&file.path));
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return skip.then_some(false);
        }
        Err(_) => return None,
    };
    if skip {
        return None;
    }
    match file.mode {
        REGULAR_FILE | 0o100_755 => {
            if !meta.is_file()
                || meta.file_type().is_symlink()
                || (meta.permissions().mode() & 0o111 != 0) != (file.mode == 0o100_755)
                || !matches_blob(&path, meta.len(), &file.oid)
            {
                return None;
            }
        }
        SYMLINK => {
            if !meta.file_type().is_symlink() {
                return None;
            }
            let target = std::fs::read_link(&path).ok()?;
            if !matches_bytes(target.as_os_str().as_bytes(), &file.oid) {
                return None;
            }
        }
        _ => return None,
    }
    Some(true)
}

pub(crate) struct CheckoutSpec<'a> {
    pub(crate) remote: &'a str,
    pub(crate) sparse: &'a [String],
    pub(crate) cone: bool,
}

pub(crate) fn verify_checkout(
    mirror: &Path,
    sha: &str,
    directory: &Path,
    spec: &CheckoutSpec<'_>,
) -> bool {
    let Ok(git_meta) = std::fs::symlink_metadata(directory.join(".git")) else {
        return false;
    };
    if !git_meta.is_dir() || git_meta.file_type().is_symlink() {
        return false;
    }
    let git = directory.join(".git");
    let Some(index_bytes) = git_ready(&git, sha, spec.remote, mirror) else {
        return false;
    };
    let Some(entries) = parse_index(&index_bytes) else {
        return false;
    };
    let packs = Packs::load(mirror);
    let Some(files) = commit_files(mirror, sha, &packs) else {
        return false;
    };
    if entries.len() != files.len() {
        return false;
    }
    let mut index: BTreeMap<Vec<u8>, IndexEntry> = BTreeMap::new();
    for entry in entries {
        if index.insert(entry.path.clone(), entry).is_some() {
            return false;
        }
    }
    let mut present: BTreeMap<Vec<u8>, &IndexEntry> = BTreeMap::new();
    let mut directories = BTreeSet::new();
    for file in &files {
        let Some(entry) = index.get(&file.path) else {
            return false;
        };
        for (at, byte) in file.path.iter().enumerate() {
            if *byte == b'/' {
                directories.insert(file.path[..at].to_vec());
            }
        }
        let skip = !sparse::selected(spec.sparse, spec.cone, &file.path);
        match check_file(directory, file, entry, skip) {
            None => return false,
            Some(true) => {
                present.insert(file.path.clone(), entry);
            }
            Some(false) => {}
        }
    }
    actual_entries(directory, &present, &directories)
}
