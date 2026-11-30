// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::mise_real::is_executable;
use crate::mise_world::{VERSION, World};

pub(crate) fn pinned_install_under(data: &Path) -> PathBuf {
    data.join("installs/aqua-jdx-mise")
        .join(VERSION)
        .join("mise/bin/mise")
}

fn pinned_install_in(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let var = |name: &str| var(name).filter(|value| !value.is_empty());
    let data = var("MISE_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| var("XDG_DATA_HOME").map(|xdg| PathBuf::from(xdg).join("mise")))
        .or_else(|| var("HOME").map(|home| PathBuf::from(home).join(".local/share/mise")))?;
    Some(pinned_install_under(&data))
}

pub(crate) fn pinned_install() -> Option<PathBuf> {
    pinned_install_in(|name| std::env::var_os(name))
}

#[test]
fn pinned_install_is_found_under_xdg_data_home() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let world = World::new()?;
    let xdg = world.root.join("xdg");
    let binary = pinned_install_under(&xdg.join("mise"));
    std::fs::create_dir_all(binary.parent().context("binary directory")?)?;
    std::fs::write(&binary, "#!/bin/sh\n")?;
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755))?;
    let found = pinned_install_in(|name| (name == "XDG_DATA_HOME").then(|| xdg.clone().into()));
    ensure!(
        found.as_deref().is_some_and(is_executable) && found.as_deref() == Some(binary.as_path()),
        "lookup found {found:?}, wanted {}",
        binary.display()
    );
    Ok(())
}

#[test]
fn pinned_install_ignores_an_empty_mise_data_dir() {
    let found = pinned_install_in(|name| match name {
        "MISE_DATA_DIR" => Some(OsString::new()),
        "XDG_DATA_HOME" => Some("/xdg".into()),
        _ => None,
    });
    assert_eq!(found, Some(pinned_install_under(Path::new("/xdg/mise"))));
}

#[test]
fn pinned_install_ignores_an_empty_xdg_data_home() {
    let found = pinned_install_in(|name| match name {
        "XDG_DATA_HOME" => Some(OsString::new()),
        "HOME" => Some("/h".into()),
        _ => None,
    });
    assert_eq!(
        found,
        Some(pinned_install_under(Path::new("/h/.local/share/mise")))
    );
}
