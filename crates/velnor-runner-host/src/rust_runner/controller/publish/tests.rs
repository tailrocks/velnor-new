// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use super::swept_tallies;
use crate::config::ConnectionId;
use crate::rust_runner::ReservationId;
use crate::rust_runner::census::{publish_swept, wait_for_rust_runner_connection_drain};

const TOKEN: &str = "0123456789abcdef0123456789abcdef";
const WAIT: Duration = Duration::from_millis(300);

fn drained_after_a_swept_startup(
    wedged: &[ReservationId],
    id: &str,
) -> Result<bool, Box<dyn std::error::Error>> {
    let state = tempfile::tempdir()?;
    std::fs::create_dir(state.path().join("connection-drain"))?;
    for name in ["first", "second"] {
        std::fs::write(state.path().join("connection-drain").join(name), TOKEN)?;
    }
    publish_swept(
        state.path(),
        "hash",
        swept_tallies(&["first", "second"], wedged),
    )?;
    Ok(wait_for_rust_runner_connection_drain(
        state.path(),
        &ConnectionId::parse(id)?,
        WAIT,
    )?)
}

#[test]
fn a_swept_startup_without_a_wedged_reservation_proves_every_connection_drained()
-> Result<(), Box<dyn std::error::Error>> {
    assert!(drained_after_a_swept_startup(&[], "first")?);
    assert!(drained_after_a_swept_startup(&[], "second")?);
    Ok(())
}

#[test]
fn a_wedged_reservation_counts_at_connection_zero_only_in_the_swept_census()
-> Result<(), Box<dyn std::error::Error>> {
    let wedged = [ReservationId::new(99).ok_or("reservation")?];
    assert!(!drained_after_a_swept_startup(&wedged, "first")?);
    assert!(drained_after_a_swept_startup(&wedged, "second")?);
    Ok(())
}
