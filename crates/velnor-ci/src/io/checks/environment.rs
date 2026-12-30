// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::check_spec::credential_name;
use crate::error::CiError;
use crate::escape::inert;

use super::super::fetch_credentials::holds_token;

const INHERITED: &[&str] = &[
    "CARGO_TERM_COLOR",
    "CI",
    "LANG",
    "LC_ALL",
    "RUSTUP_TOOLCHAIN",
    "TERM",
];
const TOOL_HOMES: &[(&str, &str)] = &[
    ("MISE_DATA_DIR", ".local/share/mise"),
    ("RUSTUP_HOME", ".rustup"),
];
const CREDENTIAL_FILES: [&str; 2] = ["credentials.toml", "credentials"];

pub(super) struct Scratch(pub(super) PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

pub(super) fn refuse_inherited_credentials() -> Result<(), CiError> {
    let mut held: Vec<String> = std::env::vars_os()
        .filter(|(name, value)| {
            let name = name.to_string_lossy();
            let proxy = name.to_ascii_uppercase().ends_with("_PROXY")
                && value.to_string_lossy().contains('@');
            !value.is_empty() && (proxy || credential_name(&name))
        })
        .map(|(name, _)| inert(&name.to_string_lossy()))
        .collect();
    held.sort();
    if held.is_empty() {
        Ok(())
    } else {
        Err(CiError::new(format!(
            "this process holds credentials ({}), which a check could read; run it from a step without them",
            held.join(", ")
        )))
    }
}

pub(super) fn trusted_path(root: &Path) -> Vec<PathBuf> {
    std::env::var_os("PATH").map_or_default(|path| {
        std::env::split_paths(&path)
            .filter(|entry| entry.is_absolute())
            .filter(|entry| fs::canonicalize(entry).is_ok_and(|real| !real.starts_with(root)))
            .collect()
    })
}

pub(super) fn resolve(root: &Path, path: &[PathBuf], name: &str) -> Result<PathBuf, CiError> {
    path.iter()
        .map(|directory| directory.join(name))
        .find(|candidate| {
            fs::metadata(candidate)
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
                && fs::canonicalize(candidate).is_ok_and(|real| !real.starts_with(root))
        })
        .ok_or_else(|| {
            CiError::new(format!(
                "no program {:?} on PATH outside the checkout",
                inert(name)
            ))
        })
}

pub(super) fn scratch() -> Result<Scratch, CiError> {
    let parent = std::env::var_os("RUNNER_TEMP")
        .filter(|path| !path.is_empty())
        .map_or_else(std::env::temp_dir, PathBuf::from);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let path = parent.join(format!("velnor-check-{}-{nanos}", std::process::id()));
    let mut builder = fs::DirBuilder::new();
    builder.mode(0o700);
    let fail = |e: io::Error| CiError::new(format!("cannot create {}: {e}", path.display()));
    builder.create(&path).map_err(fail)?;
    let scratch = Scratch(path.clone());
    for name in ["home", "tmp"] {
        builder.create(path.join(name)).map_err(fail)?;
    }
    Ok(scratch)
}

pub(super) fn environment(
    root: &Path,
    path: &[PathBuf],
    scratch: &Path,
) -> Result<Vec<(OsString, OsString)>, CiError> {
    let path =
        std::env::join_paths(path).map_err(|e| CiError::new(format!("cannot build PATH: {e}")))?;
    let mut environment: Vec<(OsString, OsString)> = vec![
        ("PATH".into(), path),
        ("HOME".into(), scratch.join("home").into()),
        ("TMPDIR".into(), scratch.join("tmp").into()),
    ];
    environment.extend(INHERITED.iter().filter_map(|name| {
        let value = std::env::var_os(name).filter(|value| !value.is_empty())?;
        Some((OsString::from(name), value))
    }));
    let home = location("HOME")?
        .map(|home| outside(root, "HOME", home))
        .transpose()?;
    let chosen = |variable: &str, default: Option<&str>| -> Result<Option<PathBuf>, CiError> {
        location(variable)?
            .or_else(|| Some(home.as_ref()?.join(default?)))
            .map(|directory| outside(root, variable, directory))
            .transpose()
    };
    for (variable, default) in TOOL_HOMES {
        let directory = chosen(variable, Some(default))?.filter(|directory| directory.is_dir());
        environment.extend(directory.map(|directory| ((*variable).into(), directory.into())));
    }
    let cargo = chosen("CARGO_HOME", None)?;
    let install = chosen("MISE_CARGO_HOME", None)?;
    let user = home
        .as_ref()
        .map(|home| outside(root, "HOME", home.join(".cargo")))
        .transpose()?;
    for cargo_home in cargo.iter().chain(&install).chain(&user) {
        refuse_registry_credentials(cargo_home)?;
    }
    let install = install
        .or_else(|| cargo.clone())
        .or_else(|| user.clone())
        .ok_or_else(|| {
            CiError::new(
                "none of HOME, CARGO_HOME and MISE_CARGO_HOME is set, so mise could point its Rust install at the scratch directory",
            )
        })?;
    environment.push(("MISE_CARGO_HOME".into(), install.into()));
    if let Some(cargo) = cargo.or(user).filter(|directory| directory.is_dir()) {
        environment.push(("CARGO_HOME".into(), cargo.into()));
    }
    Ok(environment)
}

fn location(variable: &str) -> Result<Option<PathBuf>, CiError> {
    let Some(value) = std::env::var_os(variable).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let path = PathBuf::from(value);
    if path.is_absolute() {
        Ok(Some(path))
    } else {
        Err(CiError::new(format!(
            "{variable} is not an absolute path, so the checkout could supply that directory"
        )))
    }
}

fn outside(root: &Path, variable: &str, path: PathBuf) -> Result<PathBuf, CiError> {
    let identity = |directory: &Path| {
        fs::metadata(directory)
            .ok()
            .map(|meta| (meta.dev(), meta.ino()))
    };
    let checkout = identity(root);
    let climbs = path.components().any(|part| part == Component::ParentDir);
    let inside = path
        .ancestors()
        .find(|ancestor| fs::symlink_metadata(ancestor).is_ok())
        .is_some_and(|entry| {
            fs::canonicalize(entry).map_or(true, |real| {
                real.ancestors()
                    .any(|ancestor| identity(ancestor) == checkout)
            })
        });
    if climbs || inside {
        Err(CiError::new(format!(
            "{variable} leads into the checkout, through \"..\" or through a link to nothing, so the change could supply that directory"
        )))
    } else {
        Ok(path)
    }
}

fn refuse_registry_credentials(cargo_home: &Path) -> Result<(), CiError> {
    if let Some(file) = CREDENTIAL_FILES
        .iter()
        .map(|name| cargo_home.join(name))
        .find(|file| fs::symlink_metadata(file).is_ok())
    {
        return Err(CiError::new(format!(
            "{} holds registry credentials, which a check could read",
            file.display()
        )));
    }
    if holds_token(cargo_home)? {
        return Err(CiError::new(format!(
            "a Cargo configuration under {} holds a registry token, which a check could read",
            cargo_home.display()
        )));
    }
    Ok(())
}
