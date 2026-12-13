// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use std::path::Path;

use super::{
    Census, Held, MAX_BYTES, Progress, Tally, marker_absent, publish, publish_idle, publish_swept,
    wait_for_rust_runner_connection_drain, wait_for_rust_runner_drain,
};
use crate::config::ConnectionId;
use crate::error::HostError;

const TOKEN: &str = "0123456789abcdef0123456789abcdef";
const WAIT: Duration = Duration::from_millis(300);

#[test]
fn a_marker_is_absent_only_when_the_path_does_not_exist() -> Result<(), std::io::Error> {
    let directory = tempfile::tempdir()?;
    let present = directory.path().join("present");
    std::fs::write(&present, "")?;
    assert!(marker_absent(&directory.path().join("missing")));
    assert!(!marker_absent(&present));
    assert!(!marker_absent(&present.join("below a file")));
    Ok(())
}

fn drained(
    publish: impl FnOnce(&Path, Vec<Held>, u32) -> Result<(), HostError>,
    occupied: u32,
) -> Result<(bool, bool), Box<dyn std::error::Error>> {
    let state = tempfile::tempdir()?;
    std::fs::create_dir(state.path().join("connection-drain"))?;
    std::fs::write(state.path().join("connection-drain/lab"), TOKEN)?;
    std::fs::write(state.path().join("drain"), TOKEN)?;
    let held = vec![Held {
        id: "lab".to_owned(),
        slots: 0,
        admitting: false,
    }];
    publish(state.path(), held, occupied)?;
    Ok((
        wait_for_rust_runner_drain(state.path(), WAIT)?,
        wait_for_rust_runner_connection_drain(state.path(), &ConnectionId::parse("lab")?, WAIT)?,
    ))
}

#[test]
fn the_idle_census_proves_no_drain() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(
        drained(|state, _, _| publish_idle(state, "hash"), 0)?,
        (false, false)
    );
    Ok(())
}

#[test]
fn a_swept_census_proves_only_the_drain_of_a_connection() -> Result<(), Box<dyn std::error::Error>>
{
    assert_eq!(
        drained(
            |state, held, occupied| publish_swept(state, "hash", held, occupied),
            0
        )?,
        (false, true)
    );
    Ok(())
}

#[test]
fn a_reconciled_census_proves_both_drains() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(
        drained(
            |state, held, occupied| publish(state, "hash", held, occupied),
            0
        )?,
        (true, true)
    );
    Ok(())
}

#[test]
fn an_occupied_host_proves_no_host_drain_whatever_its_tallies_say()
-> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(
        drained(
            |state, held, occupied| publish(state, "hash", held, occupied),
            1
        )?,
        (false, true)
    );
    Ok(())
}

fn census_of(
    publish: impl FnOnce(&Path, Vec<Held>, u32) -> Result<(), HostError>,
    listed: &[&str],
) -> Result<super::Census, Box<dyn std::error::Error>> {
    let state = tempfile::tempdir()?;
    let held = listed
        .iter()
        .map(|id| Held {
            id: (*id).to_owned(),
            slots: 0,
            admitting: false,
        })
        .collect();
    publish(state.path(), held, 0)?;
    Ok(super::read(state.path()).ok_or("census")?)
}

#[test]
fn a_connection_is_released_by_a_census_of_the_current_config_that_does_not_list_it()
-> Result<(), Box<dyn std::error::Error>> {
    let idle = census_of(|state, _, _| publish_idle(state, "hash"), &[])?;
    let swept = |listed: &[&str]| {
        census_of(
            |state, held, occupied| publish_swept(state, "hash", held, occupied),
            listed,
        )
    };
    let reconciled = census_of(
        |state, held, occupied| publish(state, "hash", held, occupied),
        &[],
    )?;
    assert!(!super::released(&idle, "hash", "lab", true));
    assert!(super::released(&swept(&[])?, "hash", "lab", true));
    assert!(super::released(&swept(&["other"])?, "hash", "lab", true));
    assert!(!super::released(&swept(&[])?, "hash", "lab", false));
    assert!(!super::released(&swept(&[])?, "another", "lab", true));
    assert!(!super::released(&swept(&["lab"])?, "hash", "lab", true));
    assert!(super::released(&reconciled, "hash", "lab", false));
    Ok(())
}

#[test]
fn a_swept_census_never_admits_a_connection() -> Result<(), Box<dyn std::error::Error>> {
    let state = tempfile::tempdir()?;
    let held = vec![Held {
        id: "lab".to_owned(),
        slots: 0,
        admitting: false,
    }];
    publish_swept(state.path(), "hash", held, 0)?;
    let text = std::fs::read_to_string(state.path().join("rust-runner-census.json"))?;
    let census: serde_json::Value = serde_json::from_str(&text)?;
    assert_eq!(census["progress"], "swept");
    assert_eq!(census["connections"][0]["admitting"], false);
    assert_eq!(census["connections"][0]["slots"], 0);
    Ok(())
}

#[test]
fn a_starting_census_that_lists_a_connection_proves_no_drain()
-> Result<(), Box<dyn std::error::Error>> {
    let state = tempfile::tempdir()?;
    std::fs::create_dir(state.path().join("connection-drain"))?;
    std::fs::write(state.path().join("connection-drain/lab"), TOKEN)?;
    let census = serde_json::json!({
        "config_sha256": "hash",
        "updated_unix_ms": super::now_unix_ms(),
        "drain": null,
        "progress": "starting",
        "occupied": 0,
        "connections": [{
            "id": "lab", "slots": 0, "drain": TOKEN, "request": null, "admitting": false,
        }],
    });
    std::fs::write(
        state.path().join("rust-runner-census.json"),
        census.to_string(),
    )?;
    assert!(!wait_for_rust_runner_connection_drain(
        state.path(),
        &ConnectionId::parse("lab")?,
        WAIT
    )?);
    Ok(())
}

#[test]
fn a_census_of_the_most_connections_with_the_longest_fields_fits_the_read_limit()
-> Result<(), serde_json::Error> {
    let tally = |index: usize| Tally {
        id: format!("{index:0>64}"),
        slots: u32::MAX,
        drain: Some(TOKEN.to_owned()),
        request: Some(TOKEN.to_owned()),
        admitting: true,
    };
    let census = Census {
        config_sha256: "f".repeat(64),
        updated_unix_ms: u64::MAX,
        drain: Some(TOKEN.to_owned()),
        progress: Progress::Reconciled,
        occupied: u32::MAX,
        connections: (0..crate::config::MAX_CONNECTIONS).map(tally).collect(),
    };
    let size = u64::try_from(serde_json::to_vec(&census)?.len()).unwrap_or(u64::MAX);
    assert!(
        size < MAX_BYTES,
        "{size} bytes against a limit of {MAX_BYTES}"
    );
    Ok(())
}
