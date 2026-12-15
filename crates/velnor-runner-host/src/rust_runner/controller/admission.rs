// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::process::ExitStatus;

use tokio::sync::oneshot;

use super::Run;
use super::cleanup::CleanupProof;
use super::source::LaunchGrant;
use crate::rust_runner::{JobBreach, ReservationId, TrustedFacts, census};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Closed {
    Draining,
    ConfigChanged,
    MachineUnavailable,
    RunnerFailing,
    Stopping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Admission {
    Closed(Closed),
    Open { free: u32 },
}

pub(super) enum JobExit {
    Exited(ExitStatus),
    RanAndFailed(ExitStatus),
    Breached(JobBreach),
    Stopped,
    TimedOut,
    SpawnFailed,
    AcquireFailed,
}

impl Run<'_> {
    pub(super) fn held_closed(&self) -> Option<Closed> {
        if self.stopping {
            Some(Closed::Stopping)
        } else if !self.machine_ok {
            Some(Closed::MachineUnavailable)
        } else if self.runner.is_failing() {
            Some(Closed::RunnerFailing)
        } else {
            None
        }
    }

    pub(super) fn admission(&self) -> Admission {
        if let Some(closed) = self.held_closed() {
            Admission::Closed(closed)
        } else if !census::marker_absent(&self.cx.state.join("drain")) {
            Admission::Closed(Closed::Draining)
        } else if self.config_changed() {
            Admission::Closed(Closed::ConfigChanged)
        } else {
            Admission::Open {
                free: self.slots.free(),
            }
        }
    }
}

impl JobExit {
    pub(super) fn describe(&self) -> String {
        match self {
            Self::Exited(status) => format!("exited({status})"),
            Self::RanAndFailed(status) => format!("failed_after_start({status})"),
            Self::Breached(breach) => format!("breached({breach:?})"),
            Self::Stopped => "stopped".to_owned(),
            Self::TimedOut => "timed_out".to_owned(),
            Self::SpawnFailed => "spawn_failed".to_owned(),
            Self::AcquireFailed => "acquire_failed".to_owned(),
        }
    }
}

pub(super) enum Phase {
    Launching {
        grant: LaunchGrant,
    },
    Running {
        stop: Option<oneshot::Sender<()>>,
        grant: LaunchGrant,
    },
    Proving {
        exit: JobExit,
        attempting: bool,
    },
    Quarantined,
}

pub(super) struct Slot {
    pub(super) connection: usize,
    pub(super) phase: Phase,
}

#[cfg(test)]
mod tests;

pub(super) struct Slots {
    capacity: u32,
    entries: BTreeMap<ReservationId, Slot>,
}

impl Slots {
    pub(super) const fn new(capacity: u32) -> Self {
        Self {
            capacity,
            entries: BTreeMap::new(),
        }
    }

    pub(super) fn free(&self) -> u32 {
        self.capacity
            .saturating_sub(u32::try_from(self.entries.len()).unwrap_or(u32::MAX))
    }

    pub(super) fn held_by(&self, connection: usize) -> u32 {
        let held = self
            .entries
            .values()
            .filter(|slot| slot.connection == connection)
            .count();
        u32::try_from(held).unwrap_or(u32::MAX)
    }

    pub(super) fn occupied(&self) -> u32 {
        u32::try_from(self.entries.len()).unwrap_or(u32::MAX)
    }

    pub(super) fn only_quarantined(&self) -> bool {
        self.entries
            .values()
            .all(|slot| matches!(slot.phase, Phase::Quarantined))
    }

    pub(super) fn next_free(&self, from: u64) -> Option<ReservationId> {
        let mut candidate = from.max(1);
        while let Some(taken) =
            ReservationId::new(candidate).filter(|id| self.entries.contains_key(id))
        {
            match taken.get().checked_add(1) {
                Some(next) => candidate = next,
                None if from > 1 => return self.next_free(1),
                None => return None,
            }
        }
        ReservationId::new(candidate)
    }

    pub(super) fn take(
        &mut self,
        reservation: ReservationId,
        connection: usize,
        grant: LaunchGrant,
    ) -> bool {
        if self.free() == 0 {
            return false;
        }
        self.entries.insert(
            reservation,
            Slot {
                connection,
                phase: Phase::Launching { grant },
            },
        );
        true
    }

    pub(super) fn connection_index(&self, reservation: ReservationId) -> Option<usize> {
        self.entries.get(&reservation).map(|slot| slot.connection)
    }

    pub(super) fn launching_facts(&self, reservation: ReservationId) -> Option<TrustedFacts> {
        match &self.entries.get(&reservation)?.phase {
            Phase::Launching { grant } => grant.trusted_facts(),
            Phase::Running { .. } | Phase::Proving { .. } | Phase::Quarantined => None,
        }
    }

    pub(super) fn quarantine_at_startup(&mut self, reservation: ReservationId) {
        self.entries.insert(
            reservation,
            Slot {
                connection: 0,
                phase: Phase::Quarantined,
            },
        );
    }

    pub(super) fn abandon_launch(&mut self, reservation: ReservationId) {
        if matches!(
            self.entries.get(&reservation),
            Some(Slot {
                phase: Phase::Launching { .. },
                ..
            })
        ) {
            self.entries.remove(&reservation);
        }
    }

    pub(super) fn start_running(
        &mut self,
        reservation: ReservationId,
        stop: oneshot::Sender<()>,
    ) -> bool {
        let Some(slot) = self.entries.get_mut(&reservation) else {
            return false;
        };
        let placeholder = Phase::Proving {
            exit: JobExit::SpawnFailed,
            attempting: false,
        };
        match std::mem::replace(&mut slot.phase, placeholder) {
            Phase::Launching { grant } => {
                slot.phase = Phase::Running {
                    stop: Some(stop),
                    grant,
                };
                true
            }
            other => {
                slot.phase = other;
                false
            }
        }
    }

    pub(super) fn begin_proof(
        &mut self,
        reservation: ReservationId,
        exit: JobExit,
    ) -> Option<LaunchGrant> {
        let slot = self.entries.get_mut(&reservation)?;
        if matches!(slot.phase, Phase::Proving { .. } | Phase::Quarantined) {
            return None;
        }
        let previous = std::mem::replace(
            &mut slot.phase,
            Phase::Proving {
                exit,
                attempting: false,
            },
        );
        match previous {
            Phase::Launching { grant } | Phase::Running { grant, .. } => Some(grant),
            Phase::Proving { .. } | Phase::Quarantined => None,
        }
    }

    pub(super) fn launching(&self) -> bool {
        self.entries
            .values()
            .any(|slot| matches!(slot.phase, Phase::Launching { .. }))
    }

    pub(super) fn prove_unsettled(&mut self) -> Vec<(ReservationId, usize)> {
        let mut moved = Vec::new();
        for (reservation, slot) in &mut self.entries {
            if !matches!(slot.phase, Phase::Proving { .. } | Phase::Quarantined) {
                slot.phase = Phase::Proving {
                    exit: JobExit::Stopped,
                    attempting: false,
                };
                moved.push((*reservation, slot.connection));
            }
        }
        moved
    }

    pub(super) fn stop_all(&mut self) {
        for slot in self.entries.values_mut() {
            if let Phase::Running { stop, .. } = &mut slot.phase
                && let Some(stop) = stop.take()
            {
                let _ = stop.send(());
            }
        }
    }

    pub(super) fn proving(&self) -> bool {
        self.entries
            .values()
            .any(|slot| matches!(slot.phase, Phase::Proving { .. }))
    }

    pub(super) fn settled(&self) -> bool {
        self.entries
            .values()
            .all(|slot| matches!(slot.phase, Phase::Proving { .. } | Phase::Quarantined))
    }

    pub(super) fn claim_due_proofs(&mut self) -> Vec<(ReservationId, usize)> {
        let mut due = Vec::new();
        for (reservation, slot) in &mut self.entries {
            if let Phase::Proving { attempting, .. } = &mut slot.phase
                && !*attempting
            {
                *attempting = true;
                due.push((*reservation, slot.connection));
            }
        }
        due
    }

    pub(super) fn proof_failed(&mut self, reservation: ReservationId) {
        if let Some(Slot {
            phase: Phase::Proving { attempting, .. },
            ..
        }) = self.entries.get_mut(&reservation)
        {
            *attempting = false;
        }
    }

    pub(super) fn quarantine(&mut self, reservation: ReservationId) {
        if let Some(slot) = self.entries.get_mut(&reservation)
            && matches!(slot.phase, Phase::Proving { .. })
        {
            slot.phase = Phase::Quarantined;
        }
    }

    pub(super) fn release(&mut self, proof: CleanupProof) -> Option<JobExit> {
        match self.entries.remove(&proof.into_reservation())?.phase {
            Phase::Proving { exit, .. } => Some(exit),
            Phase::Launching { .. } | Phase::Running { .. } | Phase::Quarantined => None,
        }
    }
}
