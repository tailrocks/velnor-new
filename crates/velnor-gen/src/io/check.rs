// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command as Process;

use velnor_model::RepoPath;
use velnor_rust::{
    METADATA_PATH, MISE_CONFIGS, MetadataFileError, TOOLCHAIN_PLAIN, TOOLCHAIN_TOML, metadata_file,
    metadata_roots, recorded_metadata, reduce_metadata, tool_requests, toolchain,
};

use super::{
    Error, add_manifests, manifest_file, program_trusting, read_files, read_tracked, run, toplevel,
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
    let pinned_rust = pinned_rust_version(&view.files);
    let output = cargo_metadata(
        &root,
        &manifest,
        None,
        RepositoryConfig::Ignored {
            rust_version: pinned_rust.as_deref(),
        },
    )?;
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
pub(super) enum RepositoryConfig<'a> {
    Trusted,
    Ignored { rust_version: Option<&'a str> },
}

pub(super) fn cargo_metadata(
    root: &Path,
    manifest: &RepoPath,
    cargo: Option<&Cargo<'_>>,
    config: RepositoryConfig<'_>,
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
        RepositoryConfig::Ignored { rust_version } => {
            isolated_cargo(directory, executable, &arguments, rust_version)
        }
    }
}

fn isolated_cargo(
    directory: &Path,
    executable: &str,
    arguments: &[&OsStr],
    rust_version: Option<&str>,
) -> Result<Vec<u8>, Error> {
    let direct = (executable == "cargo").then(non_mise_cargo).flatten();
    let program = direct
        .as_deref()
        .map_or(OsStr::new(executable), Path::as_os_str);
    let mut command = Process::new(program);
    command
        .args(arguments)
        .current_dir(directory)
        .env("MISE_NO_CONFIG", "1")
        .env("MISE_NO_ENV", "1")
        .env("MISE_NO_HOOKS", "1");
    if let Some(version) = rust_version {
        if direct.is_some() {
            if env_is_empty("RUSTUP_TOOLCHAIN") {
                command.env("RUSTUP_TOOLCHAIN", version);
            }
        } else if env_is_empty("MISE_RUST_VERSION") {
            command.env("MISE_RUST_VERSION", version);
        }
    }
    run(&mut command, executable, arguments)
}

fn env_is_empty(name: &str) -> bool {
    env::var_os(name).is_none_or(|value| value.is_empty())
}

fn non_mise_cargo() -> Option<PathBuf> {
    let on_path = env::var_os("PATH").into_iter().flat_map(|path| {
        env::split_paths(&path)
            .map(|dir| dir.join("cargo"))
            .collect::<Vec<_>>()
    });
    let cargo_home = env::var_os("CARGO_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".cargo"))
        })
        .into_iter()
        .map(|home| home.join("bin/cargo"));
    on_path
        .chain(cargo_home)
        .find(|candidate| candidate.is_file() && !is_mise_binary(candidate))
}

fn is_mise_binary(path: &Path) -> bool {
    fs::canonicalize(path).is_ok_and(|target| {
        target
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name == "mise" || name == "mise.exe")
    })
}

fn pinned_rust_version(files: &BTreeMap<RepoPath, Vec<u8>>) -> Option<String> {
    for path in &MISE_CONFIGS {
        let Some(bytes) = files.get(path) else {
            continue;
        };
        for tool in ["rust", "core:rust"] {
            if let Ok(Some(requests)) = tool_requests(bytes, tool)
                && requests.len() == 1
                && requests[0].os.is_none()
            {
                let version = requests[0].version.trim();
                if is_safe_toolchain(version) {
                    return Some(version.to_owned());
                }
            }
        }
    }
    let declared = [TOOLCHAIN_PLAIN, TOOLCHAIN_TOML]
        .into_iter()
        .filter_map(|path| files.get(&path).map(|bytes| (path, bytes.clone())))
        .collect::<BTreeMap<_, _>>();
    let channel = toolchain(&declared)
        .ok()
        .flatten()
        .filter(|named| named.path.is_none())
        .and_then(|named| named.channel)?;
    let channel = channel.trim();
    is_safe_toolchain(channel).then(|| channel.to_owned())
}

fn is_safe_toolchain(version: &str) -> bool {
    !version.is_empty()
        && !version.starts_with('-')
        && version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}
