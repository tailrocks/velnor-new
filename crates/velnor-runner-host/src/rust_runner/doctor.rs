// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::time::{Duration, Instant};

use super::{RustRunnerLauncher, heartbeat_readiness};
use crate::error::{HostError, RustRunnerFailure};
use crate::readiness::Readiness;
use crate::readiness_scan::controller_config;

impl RustRunnerLauncher {
    pub fn probe(&self, timeout: Duration) -> Result<(), HostError> {
        let deadline = Instant::now() + timeout;
        let within = |limit: Instant| limit.saturating_duration_since(Instant::now());
        if !self
            .clone()
            .with_orb_deadline(within(deadline))
            .machine_exists()?
        {
            return Err(HostError::RustRunner(RustRunnerFailure::MachineMissing));
        }
        self.clone()
            .with_orb_deadline(within(deadline))
            .installed_runner_digest()?;
        super::runner_binary::open(&self.runner_binary, &self.lister, within(deadline)).map(drop)
    }
}

pub fn run_rust_runner_doctor_probe(
    state: &Path,
    launcher: &RustRunnerLauncher,
    timeout: Duration,
) -> Result<serde_json::Value, HostError> {
    let configured = controller_config(state);
    let launcher = match &configured {
        Some((config, _)) => launcher.clone().for_config(config)?,
        None => launcher.clone(),
    };
    launcher.probe(timeout)?;
    let fresh = configured
        .map(|(_, sha256)| heartbeat_readiness(state, &sha256))
        .filter(|readiness| *readiness == Readiness::Ready);
    let Some(readiness) = fresh else {
        return Err(HostError::RustRunner(RustRunnerFailure::HeartbeatNotFresh));
    };
    Ok(serde_json::json!({
        "state": "completed",
        "report": {
            "machine": "reachable",
            "runner_binary": "installed",
            "heartbeat": "fresh",
        },
        "readiness": readiness,
    }))
}
