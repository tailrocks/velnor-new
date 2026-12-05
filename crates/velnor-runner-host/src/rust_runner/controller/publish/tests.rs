// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use super::{listed_at_startup, tallies};
use crate::config::ConnectionId;
use crate::rust_runner::ReservationId;
use crate::rust_runner::census::{publish_swept, wait_for_rust_runner_connection_drain};

const TOKEN: &str = "0123456789abcdef0123456789abcdef";
const WAIT: Duration = Duration::from_millis(300);

fn drained_after_a_swept_startup(
    listing: &[(&str, bool)],
    wedged: &[ReservationId],
    id: &str,
) -> Result<bool, Box<dyn std::error::Error>> {
    let state = tempfile::tempdir()?;
    std::fs::create_dir(state.path().join("connection-drain"))?;
    for (name, _) in listing {
        std::fs::write(state.path().join("connection-drain").join(name), TOKEN)?;
    }
    publish_swept(state.path(), "hash", tallies(listing, wedged), 0)?;
    Ok(wait_for_rust_runner_connection_drain(
        state.path(),
        &ConnectionId::parse(id)?,
        WAIT,
    )?)
}

#[test]
fn a_listed_connection_is_proven_drained_and_an_unlisted_one_is_not()
-> Result<(), Box<dyn std::error::Error>> {
    let listing = [("first", true), ("second", false)];
    assert!(drained_after_a_swept_startup(&listing, &[], "first")?);
    assert!(!drained_after_a_swept_startup(&listing, &[], "second")?);
    Ok(())
}

#[test]
fn a_wedged_reservation_counts_at_connection_zero_only_in_the_swept_census()
-> Result<(), Box<dyn std::error::Error>> {
    let listing = [("first", true), ("second", true)];
    let wedged = [ReservationId::new(99).ok_or("reservation")?];
    assert!(!drained_after_a_swept_startup(&listing, &wedged, "first")?);
    assert!(drained_after_a_swept_startup(&listing, &wedged, "second")?);
    Ok(())
}

#[test]
fn the_wedge_stays_attributed_to_the_first_connection_when_it_is_unlisted()
-> Result<(), Box<dyn std::error::Error>> {
    let listing = [("first", false), ("second", true)];
    let wedged = [ReservationId::new(99).ok_or("reservation")?];
    assert!(drained_after_a_swept_startup(&listing, &wedged, "second")?);
    Ok(())
}

#[test]
fn a_connection_is_listed_only_when_it_is_cleared_or_its_own_set_attempt_failed() {
    assert!(!listed_at_startup(false, false));
    assert!(listed_at_startup(false, true));
    assert!(listed_at_startup(true, false));
    assert!(listed_at_startup(true, true));
}

#[test]
fn a_cleared_connection_stays_listed_whatever_its_set_flag_does_later() {
    for set_held in [false, true] {
        assert!(listed_at_startup(true, set_held));
    }
}
