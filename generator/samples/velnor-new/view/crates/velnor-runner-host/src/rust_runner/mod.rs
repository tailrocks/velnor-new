// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::error::{HostError, RustRunnerFailure};

mod atomic;
mod census;
mod controller;
pub use controller::readiness::{HeldReport, controller_held};
mod doctor;
mod frames;
mod job;
mod machine;
mod orb;
mod paths;
mod processes;
mod provision;
mod runner_binary;
mod shape;
mod state_file;
mod store;
mod sweep;
mod teardown;
mod trusted;

pub use census::{
    parse_marker_token, wait_for_rust_runner_connection_admitted,
    wait_for_rust_runner_connection_drain, wait_for_rust_runner_drain,
};
pub use controller::{
    CONTROLLER_STOP_BUDGET, ConnectionPats, Handover, PatSource, RustRunnerExit, ShutdownSignal,
    load_connection_pat, run_rust_runner_host, supervise_rust_runner_host,
};
pub use doctor::run_rust_runner_doctor_probe;
pub(crate) use job::JobBreach;
pub use job::RunningJob;
pub use paths::ReservationId;
pub use processes::MachineProcess;
pub use shape::GuestUser;
pub use store::HostHold;
pub use teardown::detach_rust_runner_connection;
pub use trusted::TrustedFacts;

pub(crate) use trusted::{PullRequestHead, TrustedEvent, Verified};

pub use controller::host_toml_sha256;
pub(crate) use controller::{heartbeat_readiness, run_blocking};
pub(crate) use paths::{GUEST_GEN, JobPaths};

const MACHINE_NAME: &str = "velnor";
const GUEST_STORE: &str = "/var/lib/velnor";
const GUEST_RUNNER: &str = "/var/lib/velnor/bin/velnor-runner";
const GUEST_SRV: &str = "/srv/velnor";
const GUEST_CAP_RECORD: &str = "/var/lib/velnor/cap-probe";
const GIB: u64 = 1 << 30;
const DEFAULT_ORB: &str = "orb";
const COMPLETE_WRAPPER: &str =
    "\"$@\"; status=$?; printf \"\\n%s %s\\n\" velnor-orb-end \"$status\"; exit \"$status\"";
const ORB_DEADLINE: Duration = Duration::from_secs(60);
const ORB_CREATE_DEADLINE: Duration = Duration::from_mins(15);
const DEFAULT_LISTER: &str = "/bin/ls";
const DEFAULT_HOST_STORE_UNDER_ROOT: &str = "Users/Shared/velnor";
const ORB_ENVIRONMENT: &str = "VELNOR_ORB";
const RUNNER_BINARY_ENVIRONMENT: &str = "VELNOR_RUNNER_BINARY";
const RUNNER_BINARY_NAME: &str = "velnor-runner";
const PRESERVED_ENVIRONMENT: [&str; 2] = ["PATH", "HOME"];
const GUEST_ENVIRONMENT: [&str; 4] = [
    "/usr/bin/env",
    "-i",
    "PATH=/usr/sbin:/usr/bin:/sbin:/bin",
    "LC_ALL=C",
];
const OBSOLETE_DIRECTORIES: [&str; 10] = [
    "bin", "crates", "tools", "git", "gen", "cache", "records", "work", "jit", "trusted",
];

fn default_runner_binary() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(RUNNER_BINARY_NAME)))
        .unwrap_or_else(|| PathBuf::from(RUNNER_BINARY_NAME))
}

fn resolve_orb(orb: &Path) -> Option<PathBuf> {
    if orb.components().count() != 1 {
        return Some(orb.to_path_buf());
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|directory| directory.join(orb))
        .find(|candidate| is_executable_file(candidate))
}

fn is_executable_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
        && rustix::fs::accessat(
            rustix::fs::CWD,
            path,
            rustix::fs::Access::EXEC_OK,
            rustix::fs::AtFlags::EACCESS,
        )
        .is_ok()
}

static INSTALLED: OnceLock<RustRunnerLauncher> = OnceLock::new();

pub fn install_rust_runner_launcher(launcher: RustRunnerLauncher) -> Result<(), HostError> {
    INSTALLED.set(launcher).map_err(|_| HostError::Config)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustRunnerLauncher {
    orb: PathBuf,
    host_store: PathBuf,
    runner_binary: PathBuf,
    lister: PathBuf,
    disk_cap_gib: u64,
    job_limit_gib: u64,
    max_jobs: u32,
    deadline: Duration,
    redelivery: Duration,
    admin_renewal: Duration,
    machine_probe: Duration,
    until: Option<Instant>,
    unchecked_orb: bool,
}

impl RustRunnerLauncher {
    #[must_use]
    pub fn new(orb: PathBuf, host_store: PathBuf, runner_binary: PathBuf) -> Self {
        Self {
            orb,
            host_store,
            runner_binary,
            lister: DEFAULT_LISTER.into(),
            disk_cap_gib: crate::config::DEFAULT_ONE_JOB_CAP_GIB,
            job_limit_gib: crate::config::DEFAULT_JOB_LIMIT_GIB,
            max_jobs: 1,
            deadline: ORB_DEADLINE,
            redelivery: crate::launch::steady::RETRY,
            admin_renewal: controller::ADMIN_RENEWAL,
            machine_probe: controller::MACHINE_PROBE,
            until: None,
            unchecked_orb: false,
        }
    }

    #[cfg(feature = "test-support")]
    #[must_use]
    pub const fn with_unchecked_orb_for_tests(mut self) -> Self {
        self.unchecked_orb = true;
        self
    }

    pub(crate) fn for_config(self, config: &crate::config::HostConfig) -> Result<Self, HostError> {
        let cap = config
            .host
            .machine_disk_cap_gib()
            .ok_or(HostError::Config)?;
        Ok(self
            .with_machine_disk(cap, config.host.machine_disk.job_limit_gib)
            .with_max_jobs(config.host.max_jobs))
    }

    #[cfg(feature = "test-support")]
    #[must_use]
    pub const fn with_redelivery_interval_for_tests(mut self, interval: Duration) -> Self {
        self.redelivery = interval;
        self
    }

    #[cfg(feature = "test-support")]
    #[must_use]
    pub const fn with_admin_renewal_for_tests(mut self, interval: Duration) -> Self {
        self.admin_renewal = interval;
        self
    }

    #[cfg(feature = "test-support")]
    #[must_use]
    pub const fn with_machine_probe_for_tests(mut self, interval: Duration) -> Self {
        self.machine_probe = interval;
        self
    }

    pub(crate) const fn machine_probe(&self) -> Duration {
        self.machine_probe
    }

    pub(crate) const fn admin_renewal(&self) -> Duration {
        self.admin_renewal
    }

    pub(crate) const fn redelivery_interval(&self) -> Duration {
        self.redelivery
    }

    #[must_use]
    pub const fn with_machine_disk(mut self, disk_cap_gib: u64, job_limit_gib: u64) -> Self {
        self.disk_cap_gib = disk_cap_gib;
        self.job_limit_gib = job_limit_gib;
        self
    }

    #[must_use]
    pub const fn with_max_jobs(mut self, max_jobs: u32) -> Self {
        self.max_jobs = max_jobs;
        self
    }

    #[must_use]
    pub const fn job_limit_gib(&self) -> u64 {
        self.job_limit_gib
    }

    #[must_use]
    pub(crate) const fn with_orb_until(mut self, until: Instant) -> Self {
        self.until = Some(until);
        self
    }

    pub(super) fn budget(&self) -> Duration {
        self.until.map_or(self.deadline, |until| {
            until.saturating_duration_since(Instant::now())
        })
    }

    #[must_use]
    pub const fn with_orb_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn with_lister(mut self, lister: PathBuf) -> Self {
        self.lister = lister;
        self
    }

    #[must_use]
    pub fn from_environment() -> Self {
        INSTALLED.get().cloned().unwrap_or_else(|| {
            let orb =
                std::env::var_os(ORB_ENVIRONMENT).map_or_else(|| DEFAULT_ORB.into(), Into::into);
            let runner_binary = std::env::var_os(RUNNER_BINARY_ENVIRONMENT)
                .map_or_else(default_runner_binary, Into::into);
            Self::new(
                orb,
                Path::new("/").join(DEFAULT_HOST_STORE_UNDER_ROOT),
                runner_binary,
            )
        })
    }

    #[must_use]
    pub fn host_store(&self) -> &Path {
        &self.host_store
    }

    fn orb(&self) -> Result<Command, HostError> {
        let resolved = resolve_orb(&self.orb)
            .filter(|path| {
                self.unchecked_orb
                    || crate::path_trust::untrusted_path(path, rustix::process::geteuid().as_raw())
                        .is_none()
            })
            .ok_or(HostError::RustRunner(RustRunnerFailure::OrbUnsafe))?;
        let mut command = Command::new(resolved);
        command.env_clear();
        for name in PRESERVED_ENVIRONMENT {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        Ok(command)
    }

    fn guest(&self) -> Result<Command, HostError> {
        let mut command = self.orb()?;
        command
            .args(["-m", MACHINE_NAME, "-u", "root"])
            .args(GUEST_ENVIRONMENT);
        Ok(command)
    }

    pub fn guest_complete(&self, args: &[&str]) -> Result<Command, HostError> {
        let mut command = self.guest()?;
        command
            .args(["sh", "-c", COMPLETE_WRAPPER, "sh"])
            .args(args);
        Ok(command)
    }
}
