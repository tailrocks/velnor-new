// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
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
const MIRROR_MARKER: &str = "# velnor-ci crates-mirror owns this file";
const FRONT_DIRECTORIES: &[&str] = &["shims", "command-wrappers"];

fn missing_file_or_read(
    file: &Path,
    bytes_result: Result<Vec<u8>, std::io::Error>,
) -> Result<Option<Vec<u8>>, Error> {
    match bytes_result {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::File(file.into(), error)),
    }
}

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
            let Some(bytes) = missing_file_or_read(&file, fs::read(&file))? else {
                continue;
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
    let search_path = sanitized_path();
    let direct = (executable == "cargo")
        .then(|| non_mise_cargo(&search_path))
        .flatten();
    let fallback = (executable == "cargo" && direct.is_none())
        .then(|| fallback_mise_cargo(&search_path))
        .flatten();
    let program = direct
        .as_deref()
        .or(fallback.as_deref())
        .map_or(OsStr::new(executable), Path::as_os_str);
    let mut command = Process::new(program);
    command
        .args(arguments)
        .current_dir(directory)
        .env("PATH", child_path(&search_path))
        .env("MISE_NO_CONFIG", "1")
        .env("MISE_NO_ENV", "1")
        .env("MISE_NO_HOOKS", "1")
        .env("MISE_AUTO_INSTALL", "false")
        .env("MISE_EXEC_AUTO_INSTALL", "false")
        .env("RUSTUP_AUTO_INSTALL", "0");
    for key in ["HOME", "CARGO_HOME", "MISE_CARGO_HOME", "RUSTUP_HOME"] {
        if env::var_os(key).is_some_and(|value| !Path::new(&value).is_absolute()) {
            command.env_remove(key);
        }
    }
    if let Some(mise_rustup_home) = non_empty_abs_env("MISE_RUSTUP_HOME")
        && (env_is_empty("RUSTUP_HOME")
            || (!has_toolchains(Path::new(&env::var_os("RUSTUP_HOME").unwrap_or_default()))
                && has_toolchains(&mise_rustup_home)))
    {
        command.env("RUSTUP_HOME", mise_rustup_home);
    }
    if let Some(version) = rust_version {
        if env_is_empty("RUSTUP_TOOLCHAIN") {
            command.env("RUSTUP_TOOLCHAIN", version);
        }
        if env_is_empty("MISE_RUST_VERSION") {
            command.env("MISE_RUST_VERSION", version);
        }
    }
    run(&mut command, executable, arguments)
}

fn env_is_empty(name: &str) -> bool {
    env::var_os(name).is_none_or(|value| value.is_empty())
}

fn non_empty_abs_env(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

fn has_toolchains(rustup_home: &Path) -> bool {
    rustup_home.is_absolute() && rustup_home.join("toolchains").is_dir()
}

fn sanitized_path() -> OsString {
    let raw = env::var_os("PATH").unwrap_or_default();
    env::join_paths(env::split_paths(&raw).filter(|dir| dir.is_absolute())).unwrap_or_default()
}

fn child_path(search_path: &OsStr) -> OsString {
    env::join_paths(env::split_paths(search_path).filter(|dir| {
        let candidate = dir.join("cargo");
        !(is_mirror_wrapper(&candidate) || is_mbx_shim(&candidate))
    }))
    .unwrap_or_default()
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn non_mise_cargo(search_path: &OsStr) -> Option<PathBuf> {
    let on_path = env::split_paths(search_path).map(|dir| dir.join("cargo"));
    let home_candidates = ["CARGO_HOME", "MISE_CARGO_HOME"]
        .into_iter()
        .filter_map(non_empty_abs_env)
        .chain(non_empty_abs_env("HOME").map(|home| home.join(".cargo")))
        .map(|home| home.join("bin/cargo"));
    on_path
        .chain(home_candidates)
        .find(|candidate| is_executable_file(candidate) && !is_wrapper_cargo(candidate))
}

fn fallback_mise_cargo(search_path: &OsStr) -> Option<PathBuf> {
    env::split_paths(search_path)
        .map(|dir| dir.join("cargo"))
        .find(|candidate| is_executable_file(candidate) && is_mise_front(candidate))
}

fn is_wrapper_cargo(candidate: &Path) -> bool {
    is_mise_front(candidate) || is_mirror_wrapper(candidate) || is_mbx_shim(candidate)
}

fn is_mise_front(candidate: &Path) -> bool {
    let in_front = |path: &Path| {
        path.components().any(|part| {
            FRONT_DIRECTORIES
                .iter()
                .any(|front| part.as_os_str() == *front)
        })
    };
    if in_front(candidate) {
        return true;
    }
    fs::canonicalize(candidate).is_ok_and(|target| {
        in_front(&target)
            || target
                .file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|name| {
                    name == "mise"
                        || name.eq_ignore_ascii_case("mise.exe")
                        || name.starts_with("mise-")
                })
    })
}

fn is_mirror_wrapper(candidate: &Path) -> bool {
    candidate
        .parent()
        .into_iter()
        .flat_map(|dir| [Some(dir), dir.parent()])
        .flatten()
        .any(|dir| {
            fs::read_to_string(dir.join("config.toml"))
                .is_ok_and(|text| text.starts_with(MIRROR_MARKER))
                || fs::read_to_string(dir.join("velnor-cargo-mode"))
                    .is_ok_and(|text| text.starts_with("mirror="))
        })
}

fn is_mbx_shim(candidate: &Path) -> bool {
    candidate
        .parent()
        .is_some_and(|dir| dir.join("mbx-target").is_file())
        || fs::canonicalize(candidate).is_ok_and(|target| {
            target
                .file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|name| {
                    name == "mbx"
                        || name.eq_ignore_ascii_case("mbx.exe")
                        || name.starts_with("mbx-")
                })
        })
}

fn pinned_rust_version(files: &BTreeMap<RepoPath, Vec<u8>>) -> Option<String> {
    for path in &MISE_CONFIGS {
        let Some(bytes) = files.get(path) else {
            continue;
        };
        for tool in velnor_release::RUST_KEYS {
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
    version.starts_with(|first: char| first.is_ascii_alphanumeric())
        && !matches!(version, "system" | "latest")
        && !version.contains("..")
        && version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}
