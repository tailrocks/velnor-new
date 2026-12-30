// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::broker::safe_fs;
use crate::exec::ExecError;
use crate::job_path::{PinnedDir, PinnedTemp};
use crate::native::mise_committed::AcceptedConfig;

const CONFIG: &str = "mise.toml";
const LOCK: &str = "mise.lock";
const FIXED_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

pub(super) struct StoreEnv {
    pub(super) bin: PathBuf,
    pub(super) data: PathBuf,
    pub(super) shims: PathBuf,
    pub(super) cargo_home: PathBuf,
    pub(super) rustup_home: PathBuf,
}

impl StoreEnv {
    pub(super) fn directories(&self) -> [(&'static str, &Path); 4] {
        [
            ("MISE_DATA_DIR", &self.data),
            ("MISE_RUSTUP_HOME", &self.rustup_home),
            ("MISE_CARGO_HOME", &self.cargo_home),
            ("the mise binary directory", &self.bin),
        ]
    }
}

pub(super) struct Isolation {
    parent: PinnedDir,
    name: String,
    shown: PathBuf,
    removed: bool,
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn io(action: &str, path: &Path) -> impl FnOnce(std::io::Error) -> ExecError {
    let context = format!("{action} {}", path.display());
    move |source| ExecError::io(context, source)
}

fn one_component(name: &str) -> bool {
    if name.is_empty() || name.contains('/') || name.contains('\0') {
        return false;
    }
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(std::path::Component::Normal(part)) if part == name)
        && parts.next().is_none()
}

#[cfg(feature = "test-support")]
fn declared_name() -> Option<String> {
    std::env::var("VELNOR_TEST_ISOLATION_NAME").ok()
}

#[cfg(not(feature = "test-support"))]
fn declared_name() -> Option<String> {
    None
}

#[cfg(feature = "test-support")]
fn plant_declared(temp: &PinnedTemp, name: &str) -> Result<(), ExecError> {
    let Some(value) = std::env::var("VELNOR_TEST_ISOLATION_PLANT").ok() else {
        return Ok(());
    };
    let at = temp.control_shown().join(name);
    if value == "dir" {
        std::fs::create_dir(&at).map_err(io("plant", &at))?;
    } else if let Some(target) = value.strip_prefix("link:") {
        std::os::unix::fs::symlink(target, &at).map_err(io("plant", &at))?;
    }
    Ok(())
}

#[cfg(feature = "test-support")]
fn stall_cleanup() -> Result<(), ExecError> {
    let Some(marker) = std::env::var_os("VELNOR_TEST_MISE_PURGE_STALL") else {
        return Ok(());
    };
    let marker = PathBuf::from(marker);
    std::fs::write(&marker, b"").map_err(io("write", &marker))?;
    while marker.exists() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Ok(())
}

#[cfg(not(feature = "test-support"))]
fn stall_cleanup() -> Result<(), ExecError> {
    Ok(())
}

#[cfg(feature = "test-support")]
fn plant_deep(shown: &Path) -> Result<(), ExecError> {
    let Some(depth) = std::env::var("VELNOR_TEST_ISOLATION_DEEP").ok() else {
        return Ok(());
    };
    let depth: usize = depth.parse().map_err(|_| {
        ExecError::Invalid(
            "mise policy: the isolation deep fixture depth is not a number".to_owned(),
        )
    })?;
    let mut leaf = shown.join("cache");
    for index in 0..depth {
        leaf.push(format!("d{index}"));
    }
    std::fs::create_dir_all(&leaf).map_err(io("plant", &leaf))?;
    let file = leaf.join("leaf");
    std::fs::write(&file, b"x").map_err(io("plant", &file))
}

#[cfg(not(feature = "test-support"))]
fn plant_deep(_shown: &Path) -> Result<(), ExecError> {
    Ok(())
}

impl Isolation {
    pub(super) fn create(temp: &PinnedTemp, accepted: &AcceptedConfig) -> Result<Self, ExecError> {
        let name = match declared_name() {
            Some(name) if one_component(&name) => name,
            Some(_) => {
                return Err(ExecError::Invalid(
                    "mise policy: isolation name must be one path component".to_owned(),
                ));
            }
            None => format!("velnor-mise-{}", Uuid::new_v4()),
        };
        let shown = temp.control_shown().join(&name);
        let parent = temp
            .control_dir()
            .try_clone()
            .map_err(io("open", temp.control_shown()))?;
        #[cfg(feature = "test-support")]
        plant_declared(temp, &name)?;
        let root = parent
            .create_private_child(&name)
            .map_err(io("create", &shown))?;
        for name in ["config", "home", "system", "cache", "tmp"] {
            let directory = shown.join(name);
            root.create_private_child(name)
                .map_err(io("create", &directory))?;
        }
        plant_deep(&shown)?;
        let config = root
            .open_child("config", false)
            .map_err(io("open", &shown.join("config")))?;
        for (name, bytes) in [(CONFIG, &accepted.config), (LOCK, &accepted.lock)] {
            let file = shown.join("config").join(name);
            let mut handle = config
                .create_replacing(OsStr::new(name))
                .map_err(io("write", &file))?;
            handle
                .write_all(bytes.as_bytes())
                .map_err(io("write", &file))?;
        }
        Ok(Self {
            parent,
            name,
            shown,
            removed: false,
        })
    }

    #[cfg(target_os = "linux")]
    pub(super) fn write_dirs(&self) -> [PathBuf; 4] {
        ["home", "system", "cache", "tmp"].map(|name| self.shown.join(name))
    }

    pub(super) fn config_dir(&self) -> PathBuf {
        self.shown.join("config")
    }

    pub(super) fn config_file(&self) -> PathBuf {
        self.config_dir().join(CONFIG)
    }

    pub(super) fn env(&self, store: &StoreEnv) -> Vec<(String, String)> {
        let root = text(&self.shown);
        let system = format!("{root}/system");
        [
            ("PATH", format!("{}:{FIXED_PATH}", text(&store.bin))),
            ("HOME", format!("{root}/home")),
            ("MISE_CEILING_PATHS", root.clone()),
            ("MISE_SYSTEM_CONFIG_DIR", system.clone()),
            ("MISE_SYSTEM_DATA_DIR", system.clone()),
            ("MISE_SYSTEM_PLUGINS_DIRS", format!("{system}/plugins")),
            ("MISE_TRUSTED_CONFIG_PATHS", text(&self.config_dir())),
            ("MISE_DATA_DIR", text(&store.data)),
            ("MISE_SHIMS_DIR", text(&store.shims)),
            ("MISE_CACHE_DIR", format!("{root}/cache")),
            ("MISE_AUTO_INSTALL", "false".to_owned()),
            ("MISE_YES", "1".to_owned()),
            ("TMPDIR", format!("{root}/tmp")),
            ("MISE_CARGO_HOME", text(&store.cargo_home)),
            ("MISE_RUSTUP_HOME", text(&store.rustup_home)),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
    }

    fn purge(&mut self) -> Result<(), ExecError> {
        if self.removed {
            return Ok(());
        }
        self.removed = true;
        stall_cleanup()?;
        safe_fs::purge(self.parent.as_fd(), OsStr::new(&self.name)).map_err(|error| {
            ExecError::io(
                format!("remove {}", self.shown.display()),
                std::io::Error::other(error),
            )
        })
    }

    pub(super) async fn remove(self) -> Result<(), ExecError> {
        let shown = self.shown.clone();
        tokio::task::spawn_blocking(move || {
            let mut isolation = self;
            isolation.purge()
        })
        .await
        .map_err(|error| {
            ExecError::Invalid(format!(
                "the mise isolation removal task failed for {}: {error}",
                shown.display()
            ))
        })?
    }
}

impl Drop for Isolation {
    fn drop(&mut self) {
        let _ = self.purge();
    }
}
