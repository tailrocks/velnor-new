// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Child;

use anyhow::{Context, Result};

use crate::exec_support::Ran;
use crate::mise_server::Server;
use crate::mise_store::StoreMode;
use crate::mise_world::{VERSION, World, manifest, sha256_hex};

pub(crate) const BASE_URL: &str = "VELNOR_TEST_MISE_BASE_URL";
pub(crate) const DIGEST: &str = "VELNOR_TEST_MISE_SHA256";

pub(crate) fn double_path() -> PathBuf {
    manifest("tests/fixtures/mise-double/mise")
}

pub(crate) fn double_bytes() -> Result<Vec<u8>> {
    std::fs::read(double_path()).context("read the mise double")
}

pub(crate) fn double_digest() -> Result<String> {
    sha256_hex(&double_path())
}

pub(crate) fn request_path() -> String {
    let suffix = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "aarch64") => "linux-arm64",
        ("linux", _) => "linux-x64",
        (_, "aarch64") => "macos-arm64",
        _ => "macos-x64",
    };
    format!("/v{VERSION}/mise-v{VERSION}-{suffix}")
}

pub(crate) fn request_line() -> String {
    format!("GET {} HTTP/1.1", request_path())
}

pub(crate) fn unfilled() -> Result<World> {
    let mut world = World::new()?;
    world.store_mode = StoreMode::Unfilled;
    world.init_workspace(true)?;
    std::fs::create_dir_all(world.home()).context("create HOME")?;
    Ok(world)
}

pub(crate) fn tree(root: &Path) -> Result<Vec<String>> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(path) = pending.pop() {
        let meta =
            std::fs::symlink_metadata(&path).with_context(|| format!("stat {}", path.display()))?;
        let mut line = format!(
            "{} {:o} {}",
            path.display(),
            meta.permissions().mode(),
            meta.len()
        );
        if meta.is_dir() {
            for entry in std::fs::read_dir(&path)? {
                pending.push(entry?.path());
            }
        } else if meta.file_type().is_symlink() {
            let _ = write!(line, " -> {}", std::fs::read_link(&path)?.display());
        }
        found.push(line);
    }
    found.sort();
    Ok(found)
}

impl World {
    pub(crate) fn job_binary_dir(&self) -> PathBuf {
        self.home().join(".local/share/velnor/mise").join(VERSION)
    }

    pub(crate) fn job_binary(&self) -> PathBuf {
        self.job_binary_dir().join("mise")
    }

    pub(crate) fn job_home_leftovers(&self) -> Vec<String> {
        std::fs::read_dir(self.job_binary_dir()).map_or_default(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with(".mise-download-"))
                .collect()
        })
    }

    pub(crate) fn configure_job_double(&self, settings: &[(&str, &str)]) -> Result<()> {
        let directory = self.job_binary_dir();
        std::fs::create_dir_all(directory.join("tool-bin")).context("create the job bin")?;
        let mut body = format!("CALLS={}\n", self.calls_dir().display());
        for (key, value) in settings {
            let _ = writeln!(body, "{key}={value}");
        }
        std::fs::write(directory.join("double.conf"), body).context("write double.conf")
    }

    pub(crate) fn run_downloading(&self, job: &Path, server: &Server) -> Result<Ran> {
        let digest = double_digest()?;
        self.run(job, &[(BASE_URL, &server.base()), (DIGEST, &digest)])
    }

    pub(crate) fn start_downloading(&self, job: &Path, server: &Server) -> Result<Child> {
        let digest = double_digest()?;
        self.start(job, &[(BASE_URL, &server.base()), (DIGEST, &digest)])
    }

    pub(crate) fn run_with_pinned_digest(&self, job: &Path, server: &Server) -> Result<Ran> {
        self.run(job, &[(BASE_URL, &server.base())])
    }
}
