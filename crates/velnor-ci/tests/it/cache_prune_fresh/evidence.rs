// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

use super::Repo;

pub(super) fn fingerprint_path(repo: &Repo, hash: &str) -> Option<PathBuf> {
    fs::read_dir(repo.root().join("owned-target/debug/build/bin"))
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.file_name().is_some_and(|name| name == hash))
        .map(|path| path.join("fingerprint"))
        .filter(|path| path.is_dir())
}

pub(super) fn dep_info_paths(repo: &Repo, hash: &str) -> Vec<PathBuf> {
    let Some(unit) =
        fingerprint_path(repo, hash).and_then(|path| path.parent().map(Path::to_path_buf))
    else {
        return Vec::new();
    };
    fs::read_dir(unit.join("out"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "d"))
        .collect()
}
