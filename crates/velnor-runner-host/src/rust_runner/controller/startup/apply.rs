// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Instant;

use super::{Done, Step};
use crate::launch_blocking::ListenFault;
use crate::rust_runner::controller::connection::Pending;
use crate::rust_runner::controller::readiness::HeldReport;
use crate::rust_runner::{GuestUser, HostHold, ReservationId};

pub(super) fn apply(
    done: Done,
    pending: &mut [Pending],
    store_lock: &mut Option<HostHold>,
    guest: &mut Option<GuestUser>,
    swept: &mut Option<Vec<ReservationId>>,
) {
    match done {
        Done::Held(acquired) => *store_lock = Some(acquired),
        Done::Machine(user) => *guest = Some(user),
        Done::Swept(wedged) => *swept = Some(wedged),
        Done::Set(index, admin, id) => {
            pending[index].set_held = false;
            pending[index].set = Some((admin, id));
            pending[index].admin_at = Instant::now();
        }
        Done::Renewed(index, admin) => {
            if let Some((current, _)) = pending[index].set.as_mut() {
                *current = admin;
            }
            pending[index].admin_at = Instant::now();
            pending[index].renew = false;
        }
        Done::Session(index, session) => pending[index].session = Some(session),
        Done::Cleared(index) => pending[index].cleared = true,
    }
}

pub(super) fn held_of(step: Step, pending: &[Pending], error: &ListenFault) -> HeldReport {
    let connection = match step {
        Step::Set(index) | Step::Renew(index) | Step::Session(index) | Step::Clear(index) => {
            Some(pending[index].binding.connection_id.as_str().to_owned())
        }
        _ => None,
    };
    HeldReport::new(step.name(), connection, &error.to_string())
}
