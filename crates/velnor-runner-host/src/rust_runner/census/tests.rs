// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use std::path::Path;

use super::{
    Held, marker_absent, publish, publish_idle, publish_swept,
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
    publish: impl FnOnce(&Path, Vec<Held>) -> Result<(), HostError>,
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
    publish(state.path(), held)?;
    Ok((
        wait_for_rust_runner_drain(state.path(), WAIT)?,
        wait_for_rust_runner_connection_drain(state.path(), &ConnectionId::parse("lab")?, WAIT)?,
    ))
}

#[test]
fn the_idle_census_proves_no_drain() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(
        drained(|state, _| publish_idle(state, "hash"))?,
        (false, false)
    );
    Ok(())
}

#[test]
fn a_swept_census_proves_only_the_drain_of_a_connection() -> Result<(), Box<dyn std::error::Error>>
{
    assert_eq!(
        drained(|state, held| publish_swept(state, "hash", held))?,
        (false, true)
    );
    Ok(())
}

#[test]
fn a_reconciled_census_proves_both_drains() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(
        drained(|state, held| publish(state, "hash", held))?,
        (true, true)
    );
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
    publish_swept(state.path(), "hash", held)?;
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
