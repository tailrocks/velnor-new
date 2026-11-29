// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use velnor_gen::io::{Error as IoError, SAMPLE_REPOSITORY};
use velnor_model::{RepoPath, RepoView, RepositoryIdentity};
use velnor_rust::{is_rust_source, manifests, metadata_roots, reduce_metadata, wanted_files};

pub(crate) fn files_under(directory: &Path) -> Result<BTreeMap<RepoPath, Vec<u8>>, Box<dyn Error>> {
    let mut files = BTreeMap::new();
    match fs::symlink_metadata(directory) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(files),
        Err(error) => return Err(error.into()),
        Ok(metadata) if !metadata.is_dir() => {
            return Err(format!("{} is not a real directory", directory.display()).into());
        }
        Ok(_) => {}
    }
    let mut pending = vec![directory.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in fs::read_dir(&current)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = entry.path();
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() {
                let relative = path
                    .strip_prefix(directory)?
                    .to_str()
                    .ok_or("a sample path is not UTF-8")?
                    .to_owned();
                files.insert(RepoPath::new(relative)?, fs::read(&path)?);
            } else {
                return Err(format!("{} is not a regular file", path.display()).into());
            }
        }
    }
    Ok(files)
}

pub(crate) fn load(sample: &Path) -> Result<RepoView, Box<dyn Error>> {
    let recorded = files_under(&sample.join("view"))?;
    let mut tracked_paths: BTreeSet<RepoPath> = recorded.keys().cloned().collect();
    for line in fs::read_to_string(sample.join("manifests.txt"))?.lines() {
        tracked_paths.insert(RepoPath::new(line)?);
    }
    let mut symlinks = BTreeSet::new();
    let symlinks_file = sample.join("symlinks.txt");
    match fs::symlink_metadata(&symlinks_file) {
        Ok(metadata) if metadata.is_file() => {
            for line in fs::read_to_string(&symlinks_file)?.lines() {
                symlinks.insert(RepoPath::new(line)?);
            }
        }
        Ok(_) => return Err(format!("{} is not a regular file", symlinks_file.display()).into()),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(format!("{} is missing", symlinks_file.display()).into());
        }
        Err(error) => return Err(error.into()),
    }
    tracked_paths.extend(symlinks.iter().cloned());
    let wanted: BTreeSet<RepoPath> = wanted_files(&tracked_paths)
        .into_iter()
        .chain(manifests(&tracked_paths))
        .collect();
    for link in &symlinks {
        if wanted.contains(link) && !is_rust_source(link) {
            return Err(Box::new(IoError::NotRegular(link.clone())));
        }
    }
    let files = wanted
        .iter()
        .filter_map(|path| {
            recorded
                .get(path)
                .map(|bytes| (path.clone(), bytes.clone()))
        })
        .collect();
    let mut rust_metadata = BTreeMap::new();
    for json in files_under(&sample.join("cargo-metadata"))?.values() {
        let (workspace, metadata) = reduce_metadata(Path::new(SAMPLE_REPOSITORY), json)?;
        rust_metadata.insert(workspace, metadata);
    }
    let mut view = RepoView {
        repository: RepositoryIdentity::Named(
            sample
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        ),
        files,
        tracked_paths,
        symlinks,
        gitlinks: BTreeSet::default(),
        rust_metadata,
    };
    for path in velnor_rust::target_source_files(&view) {
        if let Some(bytes) = recorded.get(&path) {
            view.files.insert(path, bytes.clone());
        }
    }
    for manifest in metadata_roots(&view)? {
        let known = view.rust_metadata.iter().any(|(workspace, metadata)| {
            *workspace == manifest || metadata.members.iter().any(|m| m.manifest == manifest)
        });
        if !known {
            return Err(format!("{manifest} has no recorded cargo metadata").into());
        }
    }
    Ok(view)
}
