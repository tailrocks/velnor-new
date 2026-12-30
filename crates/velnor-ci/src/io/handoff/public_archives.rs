// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::handoff::public_registry;

use super::bundle::sha256_reader;

pub(super) fn list(cache: &Path) -> io::Result<String> {
    let mut lines: Vec<String> = digests(cache)?
        .map(|found| found.map(|(line, _)| line))
        .collect::<io::Result<_>>()?;
    lines.sort();
    Ok(lines.concat())
}

pub(super) fn discard_unlisted(cache: &Path, listed: &str) -> io::Result<()> {
    let listed: BTreeSet<&str> = listed.split_inclusive('\n').collect();
    for found in digests(cache)? {
        let (line, path) = found?;
        if !listed.contains(line.as_str()) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn digests(cache: &Path) -> io::Result<impl Iterator<Item = io::Result<(String, PathBuf)>>> {
    let mut files = Vec::new();
    for registry in real_entries(cache)? {
        let name = registry.file_name();
        let Some(name) = name.to_str().filter(|name| public_registry(name)) else {
            continue;
        };
        if registry.file_type()?.is_dir() {
            for archive in real_entries(&registry.path())? {
                let relative = format!("{name}/{}", archive.file_name().to_string_lossy());
                files.push((relative, archive));
            }
        }
    }
    Ok(files.into_iter().map(|(relative, archive)| {
        let digest = if archive.file_type()?.is_file() {
            sha256_reader(fs::File::open(archive.path())?)?
        } else {
            String::new()
        };
        Ok((format!("{digest}  {relative}\n"), archive.path()))
    }))
}

fn real_entries(directory: &Path) -> io::Result<Vec<fs::DirEntry>> {
    if fs::symlink_metadata(directory).is_ok_and(|meta| meta.is_dir()) {
        fs::read_dir(directory)?.collect()
    } else {
        Ok(Vec::new())
    }
}
