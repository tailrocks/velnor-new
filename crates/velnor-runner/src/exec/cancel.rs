// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process_group, test_kill_process_group};
use tokio::process::Child;
use tokio::sync::watch;

use super::tracking::Tracking;

pub(super) const KILL_GRACE: Duration = Duration::from_secs(5);
const GROUP_POLL: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cancel {
    None,
    Cancelled,
    Shutdown,
    CancelledThenShutdown,
}

impl Cancel {
    fn is_shutdown(self) -> bool {
        matches!(self, Self::Shutdown | Self::CancelledThenShutdown)
    }

    fn is_job_cancel(self) -> bool {
        matches!(self, Self::Cancelled | Self::CancelledThenShutdown)
    }

    fn after_cancel(self) -> Self {
        match self {
            Self::None => Self::Cancelled,
            latched => latched,
        }
    }

    fn after_shutdown(self) -> Self {
        match self {
            Self::None => Self::Shutdown,
            Self::Cancelled => Self::CancelledThenShutdown,
            latched => latched,
        }
    }
}

#[derive(Debug, Clone)]
pub struct JobCancel {
    sender: Arc<watch::Sender<Cancel>>,
    receiver: watch::Receiver<Cancel>,
}

impl JobCancel {
    #[must_use]
    pub fn new() -> Self {
        let (sender, receiver) = watch::channel(Cancel::None);
        Self {
            sender: Arc::new(sender),
            receiver,
        }
    }

    pub fn cancel(&self) {
        self.advance(Cancel::after_cancel);
    }

    pub fn shutdown(&self) {
        self.advance(Cancel::after_shutdown);
    }

    fn advance(&self, next: impl Fn(Cancel) -> Cancel) {
        self.sender.send_if_modified(|state| {
            let after = next(*state);
            let changed = after != *state;
            *state = after;
            changed
        });
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        *self.receiver.borrow() != Cancel::None
    }

    #[must_use]
    pub fn is_shutdown(&self) -> bool {
        self.receiver.borrow().is_shutdown()
    }

    #[must_use]
    pub(super) fn is_job_cancel(&self) -> bool {
        self.receiver.borrow().is_job_cancel()
    }

    pub(crate) fn adopt(&self, from: &JobCancel) {
        let state = *from.receiver.borrow();
        if state.is_job_cancel() {
            self.cancel();
        }
        if state.is_shutdown() {
            self.shutdown();
        }
    }

    pub(crate) async fn forward_to(&self, to: &JobCancel) {
        let mut receiver = self.receiver.clone();
        loop {
            let state = *receiver.borrow_and_update();
            to.adopt(self);
            if state.is_shutdown() || receiver.changed().await.is_err() {
                return;
            }
        }
    }

    pub async fn cancelled(&self) {
        self.reached(|state| state != Cancel::None).await;
    }

    pub(super) async fn shut_down(&self) {
        self.reached(Cancel::is_shutdown).await;
    }

    async fn reached(&self, wanted: impl Fn(Cancel) -> bool) {
        let mut receiver = self.receiver.clone();
        if receiver.wait_for(|state| wanted(*state)).await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

impl Default for JobCancel {
    fn default() -> Self {
        Self::new()
    }
}

pub(super) fn group_of(child: &Child) -> Option<Pid> {
    child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .and_then(Pid::from_raw)
}

#[derive(Debug)]
pub(super) struct Groups {
    live: Mutex<Live>,
}

#[derive(Debug)]
struct Live {
    groups: Vec<Pid>,
    tracking: Option<Tracking>,
}

impl Groups {
    pub(super) fn new(tracking: Option<Tracking>) -> Self {
        Self {
            live: Mutex::new(Live {
                groups: Vec::new(),
                tracking,
            }),
        }
    }

    pub(super) fn track(&self, child: &Child) {
        let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        live.groups
            .retain(|group| test_kill_process_group(*group).is_ok());
        live.groups.extend(group_of(child));
    }

    fn take(&self) -> (Vec<Pid>, Option<Tracking>) {
        let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        (std::mem::take(&mut live.groups), live.tracking.take())
    }

    pub(super) async fn finish(&self) {
        let (groups, tracking) = self.take();
        let Some(tracking) = tracking else {
            return;
        };
        kill_groups(&groups);
        let _ = tokio::task::spawn_blocking(move || tracking.reap()).await;
    }
}

fn kill_groups(groups: &[Pid]) {
    for group in groups {
        let _ = kill_process_group(*group, Signal::KILL);
    }
}

impl Drop for Groups {
    fn drop(&mut self) {
        let (groups, tracking) = self.take();
        kill_groups(&groups);
        if let Some(tracking) = tracking {
            tracking.reap();
        }
    }
}

pub(super) struct GroupGuard(Option<Pid>);

impl GroupGuard {
    pub(super) fn arm(group: Option<Pid>) -> Self {
        Self(group)
    }

    pub(super) fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if let Some(group) = self.0 {
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
}

fn group_alive(group: Pid) -> bool {
    test_kill_process_group(group).is_ok()
}

pub(super) async fn terminate(child: &mut Child, group: Option<Pid>) {
    if let Some(group) = group {
        let _ = kill_process_group(group, Signal::TERM);
    }
    let deadline = tokio::time::Instant::now() + KILL_GRACE;
    let _ = tokio::time::timeout_at(deadline, child.wait()).await;
    if let Some(group) = group {
        while group_alive(group) && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(GROUP_POLL).await;
        }
        if group_alive(group) {
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
    let _ = child.wait().await;
}
