// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use velnor_model::{RepoPath, RepoView, RepositoryIdentity, SAMPLES};
use velnor_rust::{
    is_rust_source, load_module_sources, manifests, metadata_roots, reduce_metadata, wanted_files,
};

use super::sample::SAMPLE_REPOSITORY;
use super::{Error, stage, temporary_path};
use crate::{expected_with_notes, release_ruleset};

const RULESET_SAMPLE: &str = "release-two-roots";
const RULESET_FILE: &str = "ruleset.json";
const STAGING_PREFIX: &str = ".velnor-gen-";

pub const BLESS_REFUSAL: &str = "bless refuses to run when CI or GITHUB_ACTIONS is set";

enum Change {
    Write(PathBuf, Vec<u8>),
    Remove(PathBuf),
}

fn failed(message: String) -> Error {
    Error::Repository(message)
}

pub fn sample_dirs(samples: &Path) -> Result<Vec<PathBuf>, Error> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(samples).map_err(|e| Error::File(samples.into(), e))? {
        let entry = entry.map_err(|e| Error::File(samples.into(), e))?;
        let kind = entry
            .file_type()
            .map_err(|e| Error::File(entry.path(), e))?;
        if kind.is_dir()
            && entry
                .file_name()
                .to_string_lossy()
                .starts_with(STAGING_PREFIX)
        {
            continue;
        }
        if !kind.is_dir() {
            return Err(failed(format!(
                "{} is not a real directory",
                entry.path().display()
            )));
        }
        dirs.push(entry.path());
    }
    dirs.sort();
    Ok(dirs)
}

pub fn files_under(directory: &Path) -> Result<BTreeMap<RepoPath, Vec<u8>>, Error> {
    let mut files = BTreeMap::new();
    match fs::symlink_metadata(directory) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(files),
        Err(error) => return Err(Error::File(directory.into(), error)),
        Ok(metadata) if !metadata.is_dir() => {
            return Err(failed(format!(
                "{} is not a real directory",
                directory.display()
            )));
        }
        Ok(_) => {}
    }
    let mut pending = vec![directory.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in fs::read_dir(&current).map_err(|e| Error::File(current.clone(), e))? {
            let entry = entry.map_err(|e| Error::File(current.clone(), e))?;
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|e| Error::File(path.clone(), e))?;
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() {
                let relative = path
                    .strip_prefix(directory)
                    .ok()
                    .and_then(Path::to_str)
                    .ok_or_else(|| failed(format!("{} is not UTF-8", path.display())))?
                    .to_owned();
                let bytes = fs::read(&path).map_err(|e| Error::File(path.clone(), e))?;
                files.insert(
                    RepoPath::new(relative).map_err(|e| failed(e.to_string()))?,
                    bytes,
                );
            } else {
                return Err(failed(format!("{} is not a regular file", path.display())));
            }
        }
    }
    Ok(files)
}

fn listed(file: &Path) -> Result<Vec<RepoPath>, Error> {
    fs::read_to_string(file)
        .map_err(|e| Error::File(file.into(), e))?
        .lines()
        .map(|line| RepoPath::new(line).map_err(|e| failed(e.to_string())))
        .collect()
}

pub fn load_sample(sample: &Path) -> Result<RepoView, Error> {
    let recorded = files_under(&sample.join("view"))?;
    let mut tracked_paths: BTreeSet<RepoPath> = recorded.keys().cloned().collect();
    tracked_paths.extend(listed(&sample.join("manifests.txt"))?);
    let links_file = sample.join("symlinks.txt");
    match fs::symlink_metadata(&links_file) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(failed(format!(
                "{} is not a regular file",
                links_file.display()
            )));
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(failed(format!("{} is missing", links_file.display())));
        }
        Err(error) => return Err(Error::File(links_file, error)),
    }
    let symlinks: BTreeSet<RepoPath> = listed(&links_file)?.into_iter().collect();
    tracked_paths.extend(symlinks.iter().cloned());
    let wanted: BTreeSet<RepoPath> = wanted_files(&tracked_paths)
        .into_iter()
        .chain(manifests(&tracked_paths))
        .collect();
    for link in &symlinks {
        if wanted.contains(link) && !is_rust_source(link) {
            return Err(Error::NotRegular(link.clone()));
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
        let (workspace, metadata) =
            reduce_metadata(Path::new(SAMPLE_REPOSITORY), json).map_err(Error::Metadata)?;
        rust_metadata.insert(workspace, metadata);
    }
    let name = sample.file_name().unwrap_or_default().to_string_lossy();
    let mut view = RepoView {
        repository: RepositoryIdentity::Named(name.into_owned()),
        files,
        tracked_paths,
        symlinks,
        gitlinks: BTreeSet::default(),
        executables: BTreeSet::default(),
        filtered: BTreeSet::default(),
        rust_metadata,
    };
    for manifest in metadata_roots(&view).map_err(Error::Detect)? {
        let known = view.rust_metadata.iter().any(|(workspace, metadata)| {
            *workspace == manifest || metadata.members.iter().any(|m| m.manifest == manifest)
        });
        if !known {
            return Err(failed(format!("{manifest} has no recorded cargo metadata")));
        }
    }
    load_module_sources(
        &mut view,
        |path| Ok(recorded.get(path).cloned()),
        Error::Detect,
    )?;
    Ok(view)
}

fn samples_root(root: &Path) -> Result<PathBuf, Error> {
    let samples = root.join(SAMPLES);
    if samples.is_dir() {
        return Ok(samples);
    }
    Err(failed(format!(
        "{} does not contain {SAMPLES}; pass --root as the directory that does",
        root.display()
    )))
}

fn expected_changes(sample: &Path) -> Result<Vec<Change>, Error> {
    let view = load_sample(sample)?;
    let (rendered, _) = expected_with_notes(&view).map_err(Error::Generate)?;
    let directory = sample.join("expected");
    let on_disk = files_under(&directory)?;
    let mut changes = Vec::new();
    for (path, text) in &rendered {
        if on_disk.get(path).map(Vec::as_slice) != Some(text.as_bytes()) {
            changes.push(Change::Write(
                directory.join(path.as_str()),
                text.clone().into_bytes(),
            ));
        }
    }
    for path in on_disk.keys().filter(|path| !rendered.contains_key(*path)) {
        changes.push(Change::Remove(directory.join(path.as_str())));
    }
    if sample
        .file_name()
        .is_some_and(|name| name == RULESET_SAMPLE)
    {
        let json = release_ruleset(&view).map_err(Error::Generate)?;
        let file = sample.join(RULESET_FILE);
        if fs::read(&file).ok().as_deref() != Some(json.as_bytes()) {
            changes.push(Change::Write(file.clone(), json.into_bytes()));
        }
        if temporary_path(&file).exists() {
            changes.push(Change::Remove(temporary_path(&file)));
        }
    }
    Ok(changes)
}

fn prune_empty_parents(file: &Path, stop: &Path) {
    for parent in file.ancestors().skip(1) {
        if parent == stop || fs::remove_dir(parent).is_err() {
            break;
        }
    }
}

fn remove_file(file: &Path) -> Result<(), Error> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(Error::File(file.into(), error)),
        _ => Ok(()),
    }
}

fn check_targets(changes: &[Change]) -> Result<(), Error> {
    for change in changes {
        let (file, accepts): (&Path, fn(&fs::Metadata) -> bool) = match change {
            Change::Write(file, _) => (file, |metadata| metadata.is_file()),
            Change::Remove(file) => (file, |metadata| !metadata.is_dir()),
        };
        match fs::symlink_metadata(file) {
            Ok(metadata) if !accepts(&metadata) => {
                return Err(failed(format!("{} is not a regular file", file.display())));
            }
            Err(error) if error.kind() != ErrorKind::NotFound => {
                return Err(Error::File(file.to_path_buf(), error));
            }
            _ => {}
        }
    }
    Ok(())
}

fn stage_all(changes: &[Change]) -> Result<Vec<(PathBuf, PathBuf)>, Error> {
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::new();
    for change in changes {
        if let Change::Write(file, bytes) = change {
            match stage(file, bytes) {
                Ok(temporary) => staged.push((temporary, file.clone())),
                Err(error) => {
                    for (temporary, _) in &staged {
                        fs::remove_file(temporary).ok();
                    }
                    return Err(error);
                }
            }
        }
    }
    Ok(staged)
}

pub fn bless(root: &Path) -> Result<String, Error> {
    if std::env::var_os("CI").is_some() || std::env::var_os("GITHUB_ACTIONS").is_some() {
        return Err(failed(BLESS_REFUSAL.to_owned()));
    }
    let samples = samples_root(root)?;
    let mut changes = Vec::new();
    for sample in sample_dirs(&samples)? {
        changes.extend(expected_changes(&sample)?);
    }
    if changes.is_empty() {
        return Ok("samples are up to date".to_owned());
    }
    check_targets(&changes)?;
    let staged = stage_all(&changes)?;
    let mut lines = Vec::new();
    for (temporary, file) in &staged {
        fs::rename(temporary, file).map_err(|e| Error::File(file.clone(), e))?;
        lines.push(format!("wrote {}", file.display()));
    }
    for change in &changes {
        if let Change::Remove(file) = change {
            remove_file(file)?;
            if let Some(expected) = file.ancestors().find(|dir| dir.ends_with("expected")) {
                prune_empty_parents(file, expected);
            }
            lines.push(format!("removed {}", file.display()));
        }
    }
    lines.push(format!("blessed {} file(s)", changes.len()));
    Ok(lines.join("\n"))
}
