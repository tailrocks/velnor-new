// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::readiness::HeldReport;

pub(super) const FAILURE_LIMIT: u32 = 3;

pub(super) struct RunnerFault {
    pub(super) connection: Option<String>,
    pub(super) reason: String,
}

pub(super) enum RunnerHealth {
    Working {
        failures: u32,
    },
    Failing {
        binary: String,
        checking: bool,
        fault: RunnerFault,
    },
}

impl RunnerHealth {
    pub(super) const fn new() -> Self {
        Self::Working { failures: 0 }
    }

    pub(super) const fn is_failing(&self) -> bool {
        matches!(self, Self::Failing { .. })
    }

    pub(super) fn report(&self) -> Option<HeldReport> {
        let Self::Failing { fault, .. } = self else {
            return None;
        };
        Some(HeldReport::new(
            "runner",
            fault.connection.clone(),
            &fault.reason,
        ))
    }

    pub(super) fn exited(
        &mut self,
        healthy: bool,
        binary: &str,
        fault: RunnerFault,
    ) -> Option<u32> {
        let crossed = match self {
            Self::Failing { fault: stored, .. } => {
                if !healthy {
                    *stored = fault;
                }
                return None;
            }
            Self::Working { failures } if healthy => {
                *failures = 0;
                return None;
            }
            Self::Working { failures } => {
                *failures = failures.saturating_add(1);
                let count = *failures;
                (count >= FAILURE_LIMIT).then_some(count)
            }
        };
        let count = crossed?;
        *self = Self::Failing {
            binary: binary.to_owned(),
            checking: false,
            fault,
        };
        Some(count)
    }

    pub(super) fn begin_check(&mut self) -> bool {
        match self {
            Self::Failing { checking, .. } if !*checking => {
                *checking = true;
                true
            }
            _ => false,
        }
    }

    pub(super) fn checked(&mut self, digest: Option<String>) -> bool {
        let Self::Failing {
            binary, checking, ..
        } = self
        else {
            return false;
        };
        *checking = false;
        if digest.is_some_and(|current| current != *binary) {
            *self = Self::new();
            return true;
        }
        false
    }
}
