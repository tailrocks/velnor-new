// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::mise_world::{VERSION, World};

pub(crate) fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

fn pinned_install_under(data: &Path) -> PathBuf {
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

fn pinned_at(vars: &[[&str; 2]], data: &str) {
    let got = pinned_install_in(|n| vars.iter().find(|v| v[0] == n).map(|v| v[1].into()));
    let want = pinned_install_under(Path::new(&format!("/{data}")));
    assert_eq!(got, Some(want));
}

#[test]
fn empty_mise_data_dir_is_unset() {
    pinned_at(&[["MISE_DATA_DIR", ""], ["XDG_DATA_HOME", "/x"]], "x/mise");
}

#[test]
fn empty_xdg_data_home_is_unset() {
    pinned_at(&[["XDG_DATA_HOME", ""], ["HOME", "/"]], ".local/share/mise");
}
