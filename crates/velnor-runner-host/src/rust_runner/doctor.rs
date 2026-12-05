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
        let probing = self.clone().with_orb_until(Instant::now() + timeout);
        if !probing.machine_exists()? {
            return Err(HostError::RustRunner(RustRunnerFailure::MachineMissing));
        }
        probing.installed_runner_digest()?;
        super::runner_binary::open(&probing.runner_binary, &probing.lister, probing.budget())
            .map(drop)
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
