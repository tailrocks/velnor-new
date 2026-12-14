// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, DirBuilder};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use velnor_release::SourceRepo;

use crate::error::CiError;
use crate::escape::inert;
use crate::homebrew::AttestationVerifier;

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(super) struct GhVerifier {
    gh_version: String,
    token: String,
}

struct Scratch(PathBuf);

impl Scratch {
    fn create() -> Result<Self, CiError> {
        let path = std::env::temp_dir().join(format!(
            "velnor-homebrew-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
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

impl GhVerifier {
    pub(super) fn new(gh_version: String, token: String) -> Self {
        Self { gh_version, token }
    }

    fn redact(&self, text: &str) -> String {
        let scrubbed = if self.token.is_empty() {
            text.to_owned()
        } else {
            text.replace(&self.token, "***")
        };
        inert(&scrubbed)
    }
}

impl AttestationVerifier for GhVerifier {
    fn verify(
        &self,
        name: &str,
        bytes: &[u8],
        source: &SourceRepo,
        signer: &str,
        source_ref: &str,
        commit: &str,
    ) -> Result<(), CiError> {
        let scratch = Scratch::create()?;
        let file = scratch.path().join(name);
        fs::write(&file, bytes)
            .map_err(|e| CiError::new(format!("cannot write {}: {e}", file.display())))?;
        let output = super::scrubbed_command("mise")
            .args(["--no-config", "--no-env", "--no-hooks", "exec"])
            .arg(format!("gh@{}", self.gh_version))
            .args(["--", "gh", "attestation", "verify"])
            .arg(&file)
            .args(["--repo", &source.to_string()])
            .args(["--signer-workflow", &format!("{source}/{signer}")])
            .args([
                "--source-ref",
                source_ref,
                "--source-digest",
                commit,
                "--signer-digest",
                commit,
            ])
            .arg("--deny-self-hosted-runners")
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
            "gh attestation verify {name} failed with {}: {}",
            output.status,
            self.redact(detail.trim())
        )))
    }
}
