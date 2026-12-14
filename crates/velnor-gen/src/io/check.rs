// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use velnor_model::RepoPath;
use velnor_rust::{
    METADATA_PATH, MetadataFileError, TOOLCHAIN_PLAIN, TOOLCHAIN_TOML, metadata_file,
    metadata_roots, recorded_metadata, reduce_metadata, toolchain,
};

use super::{
    Error, add_manifests, manifest_file, program_ignoring_mise_config, program_trusting,
    read_files, read_tracked, toplevel,
};

const MANIFEST: &str = "Cargo.toml";

pub fn check_metadata(directory: &Path) -> Result<(), Error> {
    let root = toplevel(directory)?;
    let inside = fs::canonicalize(directory).map_err(|e| Error::File(directory.into(), e))?;
    let relative = inside
        .strip_prefix(&root)
        .map_err(|_| {
            Error::Repository(format!(
                "{} is outside {}",
                inside.display(),
                root.display()
            ))
        })?
        .join(MANIFEST);
    let manifest =
        RepoPath::new(relative.to_string_lossy()).map_err(|e| Error::Repository(e.to_string()))?;
    refuse_toolchain_paths(&root, &inside)?;
    let mut view = read_tracked(&root)?;
    add_manifests(&mut view, |paths| read_files(&root, paths))?;
    let mut recorded = read_files(&root, &[METADATA_PATH])?;
    let on_disk = recorded.remove(&METADATA_PATH);
    view.rust_metadata =
        recorded_metadata(&view, on_disk.as_deref()).map_err(Error::MetadataFile)?;
    let output = cargo_metadata(&root, &manifest, None, RepositoryConfig::Ignored)?;
    let (workspace, fresh) = reduce_metadata(&root, &output).map_err(Error::Metadata)?;
    view.rust_metadata.insert(workspace, fresh);
    let roots = metadata_roots(&view).map_err(Error::Detect)?;
    view.rust_metadata
        .retain(|workspace, _| roots.contains(workspace));
    let expected = metadata_file(&view).map_err(Error::MetadataFile)?;
    if on_disk.as_deref() == Some(expected.as_bytes()) {
        Ok(())
    } else {
        Err(Error::MetadataFile(MetadataFileError::Differs(manifest)))
    }
}

fn refuse_toolchain_paths(root: &Path, directory: &Path) -> Result<(), Error> {
    for folder in directory
        .ancestors()
        .take_while(|folder| folder.starts_with(root))
    {
        for name in [TOOLCHAIN_PLAIN, TOOLCHAIN_TOML] {
            let file = folder.join(name.as_str());
            let bytes = match fs::read(&file) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(Error::File(file, error)),
            };
            let named = toolchain(&BTreeMap::from([(name, bytes)])).map_err(Error::Detect)?;
            if named.is_some_and(|named| named.path.is_some()) {
                return Err(Error::ToolchainPath(file));
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub struct Cargo<'a> {
    pub executable: &'a str,
    pub toolchain: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RepositoryConfig {
    Trusted,
    Ignored,
}

pub(super) fn cargo_metadata(
    root: &Path,
    manifest: &RepoPath,
    cargo: Option<&Cargo<'_>>,
    config: RepositoryConfig,
) -> Result<Vec<u8>, Error> {
    let path = manifest_file(root, manifest)?;
    let directory = path.parent().unwrap_or(root);
    let selector = cargo
        .and_then(|cargo| cargo.toolchain)
        .map(|name| format!("+{name}"));
    let selected: Vec<&OsStr> = selector.iter().map(OsStr::new).collect();
    let arguments = [
        selected.as_slice(),
        &[
            OsStr::new("metadata"),
            OsStr::new("--format-version"),
            OsStr::new("1"),
            OsStr::new("--no-deps"),
            OsStr::new("--offline"),
            OsStr::new("--manifest-path"),
            path.as_os_str(),
        ],
    ]
    .concat();
    let executable = cargo.map_or("cargo", |cargo| cargo.executable);
    match config {
        RepositoryConfig::Trusted => program_trusting(directory, root, executable, &arguments),
        RepositoryConfig::Ignored => {
            program_ignoring_mise_config(directory, executable, &arguments)
        }
    }
}
