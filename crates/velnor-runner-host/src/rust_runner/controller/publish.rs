// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::Run;
use super::admission::{Admission, Slots};
use super::connection::{Pending, Service};
use crate::rust_runner::ReservationId;
use crate::rust_runner::census::{self, Held, connection_marker, marker_absent};

pub(super) const fn listed_at_startup(cleared: bool, set_held: bool) -> bool {
    cleared || set_held
}

pub(super) fn swept_tallies(pending: &[Pending], wedged: &[ReservationId]) -> Vec<Held> {
    let listing: Vec<(&str, bool)> = pending
        .iter()
        .map(|connection| {
            (
                connection.binding.connection_id.as_str(),
                listed_at_startup(connection.cleared, connection.set_held),
            )
        })
        .collect();
    tallies(&listing, wedged)
}

fn tallies(listing: &[(&str, bool)], wedged: &[ReservationId]) -> Vec<Held> {
    let mut slots = Slots::new(u32::MAX);
    for reservation in wedged {
        slots.quarantine_at_startup(*reservation);
    }
    listing
        .iter()
        .enumerate()
        .filter(|(_, (_, listed))| *listed)
        .map(|(index, (id, _))| Held {
            id: (*id).to_owned(),
            slots: slots.held_by(index),
            admitting: false,
        })
        .collect()
}

#[cfg(test)]
mod tests;

impl Run<'_> {
    pub(super) fn publish_census(&self) {
        let held = self
            .connections
            .iter()
            .enumerate()
            .filter(|(_, live)| live.service != Service::Closed)
            .map(|(index, live)| Held {
                id: live.binding.connection_id.as_str().to_owned(),
                slots: self.slots.held_by(index),
                admitting: self.connection_open(index),
            })
            .collect();
        if let Err(error) = census::publish(
            &self.cx.state,
            &self.cx.config_sha256,
            held,
            self.slots.occupied(),
        ) {
            eprintln!("rust-runner census held: {error}");
        }
    }

    pub(super) fn admits(&self, connection: usize) -> bool {
        matches!(self.admission(), Admission::Open { free } if free > 0)
            && self.connection_open(connection)
    }

    pub(super) fn connection_open(&self, connection: usize) -> bool {
        let Some(live) = self.connections.get(connection) else {
            return false;
        };
        let marker = connection_marker(&self.cx.state, live.binding.connection_id.as_str());
        live.service == Service::Serving
            && matches!(self.admission(), Admission::Open { .. })
            && marker_absent(&marker)
    }
}
