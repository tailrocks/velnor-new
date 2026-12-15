// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::{Arc, atomic::AtomicBool};
use std::time::{Duration, Instant};

use velnor_runner_github::QueueSession;
use zeroize::Zeroizing;

use super::batch::Batch;
use super::cursor::Cursor;
use super::github::{Admin, QueueAccess};
use super::readiness::{HeldReport, Phase};
use super::sessions::CloseHistory;
use crate::config::{ApprovedJobAuthorityPolicy, RepositoryConnection};
use crate::launch_blocking::ListenFault;

pub(in crate::rust_runner) const ADMIN_RENEWAL: Duration = Duration::from_mins(20);
const ADMIN_RETRY: Duration = Duration::from_secs(30);
const DEFAULT_BRANCH_TTL: Duration = Duration::from_mins(5);
const SESSION_FAILURE_LIMIT: u32 = 3;
const REFRESH_REFUSED: &str = "unauthorized";

struct SessionFault {
    step: &'static str,
    reason: String,
    at: Instant,
}

#[derive(Clone, Copy)]
enum FaultKind {
    Session,
    Acknowledge,
}
const CLOSE_RETRY_BASE: Duration = Duration::from_secs(5);
const CLOSE_RETRY_MAX: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct CloseBackoff {
    failures: u32,
}

impl CloseBackoff {
    fn failed(&mut self, now: Instant) -> Instant {
        self.failures = self.failures.saturating_add(1);
        let multiplier = 1_u32
            .checked_shl(self.failures.saturating_sub(1))
            .unwrap_or(u32::MAX);
        now + CLOSE_RETRY_BASE
            .saturating_mul(multiplier)
            .min(CLOSE_RETRY_MAX)
    }
}

pub(super) struct DefaultBranch {
    name: String,
    fetched: Instant,
}

impl DefaultBranch {
    fn known(&self, now: Instant) -> Option<&str> {
        (now.saturating_duration_since(self.fetched) < DEFAULT_BRANCH_TTL)
            .then_some(self.name.as_str())
    }
}

pub(super) struct Pending {
    pub(super) binding: RepositoryConnection,
    pub(super) pat: Zeroizing<String>,
    pub(super) policy: ApprovedJobAuthorityPolicy,
    pub(super) set: Option<(Admin, i64)>,
    pub(super) admin_at: Instant,
    pub(super) renew: bool,
    pub(super) session: Option<QueueSession>,
    pub(super) cleared: bool,
    pub(super) set_held: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Service {
    Serving,
    Retired,
    Closed,
}

pub(super) struct Live {
    pub(super) service: Service,
    pub(super) launch_open: Arc<AtomicBool>,
    pub(super) binding: RepositoryConnection,
    pub(super) pat: Zeroizing<String>,
    pub(super) policy: ApprovedJobAuthorityPolicy,
    default_branch: Option<DefaultBranch>,
    pub(super) admin: Admin,
    pub(super) scale_set_id: i64,
    pub(super) session: QueueSession,
    pub(super) queue: QueueAccess,
    pub(super) cursor: Cursor,
    pub(super) polling: bool,
    pub(super) poll_retry_at: Option<Instant>,
    pub(super) batch: Option<Batch>,
    pub(super) refreshing: bool,
    session_failures: u32,
    ack_refusals: u32,
    session_fault: Option<SessionFault>,
    ack_fault: Option<SessionFault>,
    pub(super) closing: bool,
    pub(super) close_due: Instant,
    pub(super) close_history: CloseHistory,
    pub(super) close_backoff: CloseBackoff,
    pub(super) admin_due: Instant,
    renewal: Duration,
}

impl Pending {
    pub(super) fn into_live(
        self,
        redelivery: Duration,
        renewal: Duration,
    ) -> Result<Live, ListenFault> {
        let (Some((admin, scale_set_id)), Some(session)) = (self.set, self.session) else {
            return Err(crate::error::HostError::RustRunner(
                crate::error::RustRunnerFailure::TaskFailed,
            )
            .into());
        };
        let queue = QueueAccess::of(&session, &admin)?;
        Ok(Live {
            service: Service::Serving,
            launch_open: Arc::new(AtomicBool::new(true)),
            binding: self.binding,
            pat: self.pat,
            policy: self.policy,
            default_branch: None,
            admin,
            scale_set_id,
            session,
            queue,
            cursor: Cursor::new(redelivery),
            polling: false,
            poll_retry_at: None,
            batch: None,
            refreshing: false,
            session_failures: 0,
            ack_refusals: 0,
            session_fault: None,
            ack_fault: None,
            closing: false,
            close_due: Instant::now(),
            close_history: CloseHistory::Untried,
            close_backoff: CloseBackoff::default(),
            admin_due: self.admin_at + renewal,
            renewal,
        })
    }

    pub(super) fn admin_age(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.admin_at)
    }
}

#[cfg(test)]
mod tests;

impl Live {
    pub(super) fn close_failed(&mut self, now: Instant) {
        self.close_due = self.close_backoff.failed(now);
    }

    pub(super) fn known_default_branch(&self, now: Instant) -> Option<String> {
        self.default_branch
            .as_ref()
            .and_then(|branch| branch.known(now))
            .map(str::to_owned)
    }

    pub(super) fn remember_default_branch(&mut self, name: &str, now: Instant) {
        self.default_branch = Some(DefaultBranch {
            name: name.to_owned(),
            fetched: now,
        });
    }

    pub(super) fn session_healthy(&mut self) {
        self.session_failures = 0;
        self.session_fault = None;
    }

    pub(super) const fn session_failed(&mut self) {
        self.session_failures = self.session_failures.saturating_add(1);
    }

    pub(super) fn session_expired(&mut self) {
        self.session_failed();
        self.remember(FaultKind::Session, "poll", REFRESH_REFUSED, false);
    }

    pub(super) fn session_failed_because(&mut self, step: &'static str, reason: &str) {
        self.session_failed();
        self.remember(FaultKind::Session, step, reason, true);
    }

    pub(super) fn acknowledged(&mut self) {
        self.ack_refusals = 0;
        self.ack_fault = None;
    }

    pub(super) fn queue_drained(&mut self) {
        if !self.cursor.holds_deferred() {
            self.acknowledged();
        }
    }

    pub(super) fn acknowledge_refused(&mut self) {
        self.ack_refusals = self.ack_refusals.saturating_add(1);
        self.remember(FaultKind::Acknowledge, "acknowledge", REFRESH_REFUSED, true);
    }

    fn remember(&mut self, kind: FaultKind, step: &'static str, reason: &str, replace: bool) {
        let slot = match kind {
            FaultKind::Session => &mut self.session_fault,
            FaultKind::Acknowledge => &mut self.ack_fault,
        };
        if !replace && slot.is_some() {
            return;
        }
        *slot = Some(SessionFault {
            step,
            reason: reason.to_owned(),
            at: Instant::now(),
        });
    }

    fn report(&self) -> Option<(Instant, HeldReport)> {
        let fault = self.published_fault()?;
        Some((
            fault.at,
            HeldReport::new(
                fault.step,
                Some(self.binding.connection_id.as_str().to_owned()),
                &fault.reason,
            ),
        ))
    }

    fn published_fault(&self) -> Option<&SessionFault> {
        let session = (self.session_failures >= SESSION_FAILURE_LIMIT)
            .then_some(self.session_fault.as_ref())
            .flatten();
        let acknowledge = (self.ack_refusals >= SESSION_FAILURE_LIMIT)
            .then_some(self.ack_fault.as_ref())
            .flatten();
        match (session, acknowledge) {
            (Some(session), Some(acknowledge)) if acknowledge.at >= session.at => Some(acknowledge),
            (Some(session), _) => Some(session),
            (None, acknowledge) => acknowledge,
        }
    }

    pub(super) fn pollable(&self) -> bool {
        self.service == Service::Serving && !self.polling && !self.refreshing
    }

    pub(super) const fn session_failing(&self) -> bool {
        self.session_failures >= SESSION_FAILURE_LIMIT || self.ack_refusals >= SESSION_FAILURE_LIMIT
    }

    pub(super) fn renewed(&mut self, now: Instant, admin: Option<Admin>) {
        self.refreshing = false;
        match admin {
            Some(admin) => {
                self.admin = admin;
                self.admin_due = now + self.renewal;
            }
            None => self.admin_due = now + ADMIN_RETRY,
        }
    }

    pub(super) fn refreshed(
        &mut self,
        now: Instant,
        renewed: Result<(Admin, QueueSession), ListenFault>,
    ) -> Result<(), ListenFault> {
        self.refreshing = false;
        let (admin, session) = match renewed {
            Ok(pair) => pair,
            Err(error) => {
                self.session_failed_because("session", &error.to_string());
                self.poll_retry_at = Some(now + crate::launch::steady::RETRY);
                return Ok(());
            }
        };
        self.queue = QueueAccess::of(&session, &admin)?;
        self.admin = admin;
        self.session = session;
        if self.session_failures >= 2 {
            self.poll_retry_at = Some(now + crate::launch::steady::RETRY);
        }
        self.admin_due = now + self.renewal;
        Ok(())
    }
}

impl super::Run<'_> {
    pub(super) fn heartbeat_phase(&self) -> Phase {
        if !self.machine_ok {
            Phase::MachineUnavailable
        } else if self.runner.is_failing() {
            Phase::RunnerFailing
        } else if self
            .connections
            .iter()
            .any(|live| live.service != Service::Closed && live.session_failing())
        {
            Phase::SessionFailing
        } else {
            Phase::Ready
        }
    }

    pub(super) fn failing_held(&self, phase: Phase) -> Option<HeldReport> {
        match phase {
            Phase::RunnerFailing => self.runner.report(),
            Phase::SessionFailing => self
                .connections
                .iter()
                .filter(|live| live.service != Service::Closed && live.session_failing())
                .filter_map(Live::report)
                .max_by_key(|(at, _)| *at)
                .map(|(_, report)| report),
            Phase::Startup
            | Phase::WaitingForCredentials
            | Phase::MachineUnavailable
            | Phase::Ready => None,
        }
    }
}
