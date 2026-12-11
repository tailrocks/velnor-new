// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Stdio;
use std::sync::{Mutex, PoisonError};

use super::parse;
use crate::error::{HostError, RustRunnerFailure};
use crate::rust_runner::machine::failure;
use crate::rust_runner::runner_binary::{self, Snapshot};
use crate::rust_runner::{GUEST_RUNNER, RustRunnerLauncher, orb};

static REFRESH: Mutex<()> = Mutex::new(());

const RUNNER_STAGE: &str = "/var/lib/velnor/bin/.stage";
const STAGE_WRITER: &str = r#"set -e; umask 077; rm -f -- "$1"; cat > "$1"; chmod 0700 -- "$1""#;

impl RustRunnerLauncher {
    pub fn installed_runner_digest(&self) -> Result<String, HostError> {
        self.installed_digest()?
            .ok_or_else(|| failure(RustRunnerFailure::BinaryCopy))
    }

    fn installed_digest(&self) -> Result<Option<String>, HostError> {
        let owned = self
            .stat(&[GUEST_RUNNER])?
            .get(GUEST_RUNNER)
            .is_some_and(|entry| entry.is(super::REGULAR_FILE, 0o755));
        if owned {
            self.sha256_of(GUEST_RUNNER)
        } else {
            Ok(None)
        }
    }

    fn sha256_of(&self, path: &str) -> Result<Option<String>, HostError> {
        let sum = self.read(&["sha256sum", path])?;
        Ok(sum.success().then(|| parse::digest(&sum.text)).flatten())
    }

    pub fn refresh_guest_runner(&self) -> Result<(), HostError> {
        self.refresh_runner_while(&|| true).map(drop)
    }

    pub(in crate::rust_runner) fn refresh_runner_while(
        &self,
        open: &dyn Fn() -> bool,
    ) -> Result<bool, HostError> {
        let _refreshing = REFRESH.lock().unwrap_or_else(PoisonError::into_inner);
        if !open() {
            return Ok(false);
        }
        let runner = self.snapshot_runner()?;
        if self.installed_digest()?.as_deref() == Some(runner.digest.as_str()) {
            return Ok(true);
        }
        let staged = self.stage_runner(runner);
        if staged.is_err() {
            let _ = self.apply(&["rm", "-f", "--", RUNNER_STAGE]);
        }
        staged.map(|()| true)
    }

    fn snapshot_runner(&self) -> Result<Snapshot, HostError> {
        runner_binary::snapshot(
            &self.runner_binary,
            &self.lister,
            self.budget(),
            &self.host_store,
        )
    }

    fn stage_runner(&self, runner: Snapshot) -> Result<(), HostError> {
        let Snapshot { file, digest } = runner;
        let digest = digest.as_str();
        let mut command = self.guest()?;
        command.args(["sh", "-c", STAGE_WRITER, "sh", RUNNER_STAGE]);
        let streamed = orb::run_with_stdin(command, self.budget(), false, Stdio::from(file))
            .map_err(failure)?;
        if !streamed.status.success() {
            return Err(failure(RustRunnerFailure::MachineProvision));
        }
        if self.sha256_of(RUNNER_STAGE)?.as_deref() != Some(digest) {
            return Err(failure(RustRunnerFailure::BinaryCopy));
        }
        self.apply(&["chmod", "0755", "--", RUNNER_STAGE])?;
        self.apply(&["mv", "-fT", "--", RUNNER_STAGE, GUEST_RUNNER])?;
        if self.installed_digest()?.as_deref() == Some(digest) {
            Ok(())
        } else {
            let _ = self.apply(&["rm", "-f", "--", GUEST_RUNNER]);
            Err(failure(RustRunnerFailure::BinaryCopy))
        }
    }
}
