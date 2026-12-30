// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs::{self, DirEntry};
use std::io;
use std::path::Path;

use crate::handoff::public_registry;

use super::bundle::sha256_reader;

pub(super) fn list(cache: &Path) -> io::Result<String> {
    let mut lines = Vec::new();
    for registry in entries(cache)? {
        if named_crates_io(&registry) && registry.file_type()?.is_dir() {
            for archive in entries(&registry.path())? {
                lines.extend(line(&registry, &archive)?);
            }
        }
    }
    lines.sort();
    Ok(lines.concat())
}

pub(super) fn discard_unlisted(cache: &Path, listed: &str) -> io::Result<()> {
    if fs::symlink_metadata(cache).is_ok_and(|meta| !meta.is_dir()) {
        return fs::remove_file(cache);
    }
    let listed: BTreeSet<&str> = listed.split_inclusive('\n').collect();
    for registry in entries(cache)? {
        let ascii = registry.file_name().to_str().is_some_and(str::is_ascii);
        if ascii && !named_crates_io(&registry) {
            continue;
        }
        if !ascii || !registry.file_type()?.is_dir() {
            remove(&registry)?;
            continue;
        }
        for archive in entries(&registry.path())? {
            if !line(&registry, &archive)?.is_some_and(|line| listed.contains(line.as_str())) {
                remove(&archive)?;
            }
        }
    }
    Ok(())
}

fn entries(directory: &Path) -> io::Result<Vec<DirEntry>> {
    match fs::read_dir(directory) {
        Ok(entries) => entries.collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

fn named_crates_io(entry: &DirEntry) -> bool {
    public_registry(&entry.file_name().to_string_lossy().to_ascii_lowercase())
}

fn remove(entry: &DirEntry) -> io::Result<()> {
    if entry.file_type()?.is_dir() {
        fs::remove_dir_all(entry.path())
    } else {
        fs::remove_file(entry.path())
    }
}

fn line(registry: &DirEntry, archive: &DirEntry) -> io::Result<Option<String>> {
    if !archive.file_type()?.is_file() {
        return Ok(None);
    }
    let digest = sha256_reader(fs::File::open(archive.path())?)?;
    Ok(Some(format!(
        "{digest}  {}/{}\n",
        registry.file_name().to_string_lossy(),
        archive.file_name().to_string_lossy()
    )))
}
