// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub(crate) struct MiseShimEnv {
    root: velnor_test_support::ScratchDir,
    use_cargo_home: bool,
    path: OsString,
}

impl MiseShimEnv {
    pub(crate) fn new(
        name: &str,
        channel: &str,
        use_cargo_home: bool,
    ) -> Result<Self, Box<dyn Error>> {
        let root = velnor_test_support::ScratchDir::new(crate::scratch_name("mise-shim", name))
            .canonicalized()?;
        let base = root.path().to_path_buf();
        let mise = mise_binary()?;
        let rustup = rustup_binary()?;
        let cargo_bin = active_cargo(&rustup, channel)?;
        let toolchain_bin = cargo_bin.parent().ok_or("no toolchain bin")?;
        let actual_rustup_home = toolchain_bin
            .parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
            .ok_or("no rustup home")?;
        for dir in [
            "empty-home",
            "mise-shims",
            "mise-data/installs/rust",
            "mise-config",
            "mise-cache",
            "mise-state",
            "rustup-home",
            "rust-bin",
            "cargo-home/bin",
            "mise-cargo-home/bin",
        ] {
            fs::create_dir_all(base.join(dir))?;
        }
        fs::write(base.join("empty.toml"), "")?;
        symlink(
            actual_rustup_home.join("toolchains"),
            base.join("rustup-home/toolchains"),
        )?;
        link_toolchain_bins(
            &base,
            &mise,
            &rustup,
            toolchain_bin,
            channel,
            use_cargo_home,
        )?;
        let path = shim_path(&base)?;
        Ok(Self {
            root,
            use_cargo_home,
            path,
        })
    }

    pub(crate) fn base(&self) -> &Path {
        self.root.path()
    }

    pub(crate) fn path(&self) -> &OsStr {
        &self.path
    }

    pub(crate) fn command(&self, checkout_path: &Path) -> Command {
        let base = self.root.path();
        let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
        velnor_test_support::clear_mise_activation(&mut command);
        command
            .arg("check-metadata")
            .current_dir(checkout_path)
            .env("HOME", base.join("empty-home"))
            .env("PATH", &self.path)
            .env("CARGO_HOME", base.join("cargo-home"))
            .env("RUSTUP_HOME", base.join("rustup-home"))
            .env("MISE_DATA_DIR", base.join("mise-data"))
            .env("MISE_CONFIG_DIR", base.join("mise-config"))
            .env("MISE_CACHE_DIR", base.join("mise-cache"))
            .env("MISE_STATE_DIR", base.join("mise-state"))
            .env("MISE_SHIMS_DIR", base.join("mise-shims"))
            .env("MISE_GLOBAL_CONFIG_FILE", base.join("empty.toml"))
            .env("MISE_SYSTEM_CONFIG_FILE", base.join("empty.toml"));
        if self.use_cargo_home {
            command.env_remove("MISE_CARGO_HOME");
        } else {
            command.env("MISE_CARGO_HOME", base.join("mise-cargo-home"));
        }
        for key in [
            "RUSTUP_AUTO_INSTALL",
            "MISE_AUTO_INSTALL",
            "MISE_EXEC_AUTO_INSTALL",
            "MISE_OFFLINE",
            "RUSTUP_TOOLCHAIN",
            "MISE_RUST_VERSION",
            "MISE_TRUSTED_CONFIG_PATHS",
            "MISE_RUSTUP_HOME",
            "CARGO",
            "VELNOR_CARGO_REAL",
            "VELNOR_CARGO_SHIM_MODE",
            "MBX_CARGO_SHIM_MODE",
            "VELNOR_CARGO_CONFIG",
            "VELNOR_CARGO_WRAPPER",
            "VELNOR_CARGO_MBX",
            "RUSTC",
            "RUSTC_WRAPPER",
        ] {
            command.env_remove(key);
        }
        command
    }

    pub(crate) fn run_check_metadata(
        &self,
        checkout_path: &Path,
    ) -> Result<Output, Box<dyn Error>> {
        Ok(self.command(checkout_path).output()?)
    }
}

fn link_toolchain_bins(
    base: &Path,
    mise: &Path,
    rustup: &Path,
    toolchain_bin: &Path,
    channel: &str,
    use_cargo_home: bool,
) -> Result<(), Box<dyn Error>> {
    for tool in ["cargo", "rustc", "rustdoc", "rustup"] {
        let source = if tool == "rustup" {
            rustup.to_path_buf()
        } else {
            toolchain_bin.join(tool)
        };
        symlink(source, base.join("rust-bin").join(tool))?;
    }
    symlink(
        base.join("rust-bin"),
        base.join("mise-data/installs/rust").join(channel),
    )?;
    symlink(mise, base.join("mise-shims/cargo"))?;
    if use_cargo_home {
        symlink(rustup, base.join("cargo-home/bin/cargo"))?;
        symlink(rustup, base.join("cargo-home/bin/rustc"))?;
    } else {
        symlink(rustup, base.join("mise-cargo-home/bin/cargo"))?;
    }
    Ok(())
}

fn shim_path(base: &Path) -> Result<OsString, Box<dyn Error>> {
    let mut dirs = vec![base.join("mise-shims")];
    let mut seen = BTreeSet::new();
    for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        if !dir.join("cargo").exists() && seen.insert(dir.clone()) {
            dirs.push(dir);
        }
    }
    Ok(std::env::join_paths(dirs)?)
}

pub(crate) fn mise_binary() -> Result<PathBuf, Box<dyn Error>> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let candidate = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join("mise"))
        .chain(home.map(|dir| dir.join(".local/bin/mise")))
        .find(|path| path.is_file())
        .ok_or("Mise unavailable: integration requires a real installed Mise binary")?;
    Ok(fs::canonicalize(candidate)?)
}

fn rustup_binary() -> Result<PathBuf, Box<dyn Error>> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let cargo_home = std::env::var_os("CARGO_HOME").map(PathBuf::from);
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|dir| {
            !dir.components().any(|part| {
                matches!(
                    part.as_os_str().to_str(),
                    Some("shims" | "command-wrappers")
                )
            })
        })
        .map(|dir| dir.join("rustup"))
        .chain(cargo_home.map(|dir| dir.join("bin/rustup")))
        .chain(home.map(|dir| dir.join(".cargo/bin/rustup")))
        .filter_map(|path| fs::canonicalize(path).ok())
        .find(|path| {
            path.file_stem().and_then(|s| s.to_str()) == Some("rustup")
                && Command::new(path)
                    .arg("--version")
                    .output()
                    .is_ok_and(|out| out.status.success() && out.stdout.starts_with(b"rustup "))
        })
        .ok_or_else(|| {
            "rustup unavailable: integration requires a real installed rustup binary".into()
        })
}

fn active_cargo(rustup: &Path, channel: &str) -> Result<PathBuf, Box<dyn Error>> {
    let output = Command::new(rustup)
        .env("RUSTUP_TOOLCHAIN", channel)
        .args(["which", "cargo"])
        .output()?;
    assert!(output.status.success(), "{output:?}");
    Ok(PathBuf::from(String::from_utf8(output.stdout)?.trim()))
}

pub(crate) fn own_channel() -> Result<String, Box<dyn Error>> {
    let own: toml::Value = toml::from_str(include_str!("../../../../rust-toolchain.toml"))?;
    Ok(own["toolchain"]["channel"]
        .as_str()
        .ok_or("the repository pins no channel")?
        .to_owned())
}

pub(crate) fn write_wrapper(
    checkout_path: &Path,
    marker: &Path,
) -> Result<PathBuf, Box<dyn Error>> {
    let script = checkout_path.join("wrapper.sh");
    write_trap_script(&script, marker)?;
    Ok(script)
}

pub(crate) fn write_trap_script(script: &Path, marker: &Path) -> Result<(), Box<dyn Error>> {
    if let Some(parent) = script.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        script,
        format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
    )?;
    fs::set_permissions(script, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

pub(crate) fn write_env_recorder(script: &Path, env_log: &Path) -> Result<(), Box<dyn Error>> {
    if let Some(parent) = script.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        script,
        format!(
            "#!/bin/sh\nenv > '{}'\nprintf 'recorded\\n' >&2\nexit 1\n",
            env_log.display()
        ),
    )?;
    fs::set_permissions(script, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

pub(crate) fn symlink_cargo(bin_dir: &Path, target: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(bin_dir)?;
    symlink(target, bin_dir.join("cargo"))?;
    Ok(())
}
