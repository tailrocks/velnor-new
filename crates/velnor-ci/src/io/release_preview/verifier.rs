// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, DirBuilder};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::CiError;
use crate::escape::inert;
use crate::github::Repo;
use crate::release_preview::{VersionVerifier, preview_attestation_argv};

const MISE_ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "HOME",
    "TMPDIR",
    "MISE_DATA_DIR",
    "MISE_CACHE_DIR",
    "MISE_STATE_DIR",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
];

static SCRATCH_SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn create() -> Result<Self, CiError> {
        let path = std::env::temp_dir().join(format!(
            "velnor-preview-verify-{}-{}",
            std::process::id(),
            SCRATCH_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|e| CiError::new(format!("cannot create {}: {e}", path.display())))?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

pub(super) struct GhVersionVerifier {
    pub(super) gh_version: String,
    pub(super) token: String,
}

impl GhVersionVerifier {
    fn redact(&self, text: &str) -> String {
        let scrubbed = if self.token.is_empty() {
            text.to_owned()
        } else {
            text.replace(&self.token, "***")
        };
        inert(&scrubbed)
    }
}

impl VersionVerifier for GhVersionVerifier {
    fn verify(
        &self,
        repo: &Repo,
        bytes: &[u8],
        default_branch: &str,
        commit: &str,
    ) -> Result<(), CiError> {
        let scratch = Scratch::create()?;
        let file = scratch.path().join("VERSION");
        fs::write(&file, bytes)
            .map_err(|e| CiError::new(format!("cannot write {}: {e}", file.display())))?;
        let argv = preview_attestation_argv(repo, &file, default_branch, commit);
        let mut command = Command::new("mise");
        command
            .env_clear()
            .args(["--no-config", "--no-env", "--no-hooks", "exec"])
            .arg(format!("gh@{}", self.gh_version))
            .args(["--", "gh"])
            .args(&argv);
        for name in MISE_ENV_ALLOWLIST {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        let output = command
            .env("GH_TOKEN", &self.token)
            .output()
            .map_err(|e| CiError::new(self.redact(&format!("cannot start mise: {e}"))))?;
        if output.status.success() {
            return Ok(());
        }
        let detail = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        Err(CiError::new(format!(
            "gh attestation verify VERSION failed with {}: {}",
            output.status,
            self.redact(detail.trim())
        )))
    }
}
