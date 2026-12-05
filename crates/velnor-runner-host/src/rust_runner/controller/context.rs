// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use super::readiness::{self, Phase};
use crate::rust_runner::RustRunnerLauncher;
use crate::rust_runner::census::{self, Held};

pub(super) struct Context {
    pub(super) state: PathBuf,
    pub(super) config_sha256: String,
    pub(super) launcher: RustRunnerLauncher,
    pub(super) swept: Mutex<Option<(Vec<Held>, u32)>>,
}

impl Context {
    pub(super) fn settle(&self, held: Vec<Held>, occupied: u32) {
        *self.swept.lock().unwrap_or_else(PoisonError::into_inner) = Some((held, occupied));
    }

    pub(super) fn beat(&self, phase: Phase) {
        if let Err(error) = readiness::write(&self.state, &self.config_sha256, phase) {
            eprintln!("rust-runner heartbeat held: {error}");
        }
    }

    pub(super) fn beat_idle(&self, phase: Phase) {
        self.beat(phase);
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
