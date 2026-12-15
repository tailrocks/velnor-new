// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use super::connection::Pending;
use super::readiness::{self, HeldReport, Phase};
use crate::rust_runner::census::{self, Held};
use crate::rust_runner::{ReservationId, RustRunnerLauncher};

pub(super) struct Context {
    pub(super) state: PathBuf,
    pub(super) config_sha256: String,
    pub(super) launcher: RustRunnerLauncher,
    pub(super) swept: Mutex<Option<(Vec<Held>, u32)>>,
    pub(super) held: Mutex<Option<HeldReport>>,
}

impl Context {
    pub(super) fn settle(&self, pending: &[Pending], wedged: &[ReservationId]) {
        let held = super::publish::swept_tallies(pending, wedged);
        let occupied = u32::try_from(wedged.len()).unwrap_or(u32::MAX);
        *self.swept.lock().unwrap_or_else(PoisonError::into_inner) = Some((held, occupied));
    }

    pub(super) fn beat(&self, phase: Phase, failing: Option<HeldReport>) {
        let held = match phase {
            Phase::Ready => None,
            Phase::RunnerFailing | Phase::SessionFailing => failing,
            Phase::Startup | Phase::WaitingForCredentials | Phase::MachineUnavailable => self
                .held
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        };
        if let Err(error) = readiness::write(&self.state, &self.config_sha256, phase, held) {
            eprintln!("rust-runner heartbeat held: {error}");
        }
    }

    pub(super) fn hold(&self, held: HeldReport) {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = Some(held);
    }

    pub(super) fn release(&self) {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    pub(super) fn beat_idle(&self, phase: Phase) {
        self.beat(phase, None);
        let swept = self
            .swept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let published = match swept {
            None => census::publish_idle(&self.state, &self.config_sha256),
            Some((held, occupied)) => {
                census::publish_swept(&self.state, &self.config_sha256, held, occupied)
            }
        };
        if let Err(error) = published {
            eprintln!("rust-runner census held: {error}");
        }
    }
}
