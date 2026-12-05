// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use velnor_runner_host::{
    ConnectionId, Readiness, controller_readiness, wait_for_rust_runner_connection_drain,
    wait_for_rust_runner_drain,
};

type Check = Result<(), Box<dyn Error>>;

const TOKEN: &str = "0123456789abcdef0123456789abcdef";
const WAIT: Duration = Duration::from_secs(2);
const SLACK: Duration = Duration::from_secs(10);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(0))
}

fn state_with_markers() -> Result<tempfile::TempDir, Box<dyn Error>> {
    let state = tempfile::tempdir()?;
    std::fs::create_dir(state.path().join("connection-drain"))?;
    std::fs::write(state.path().join("connection-drain/lab"), TOKEN)?;
    std::fs::write(state.path().join("drain"), TOKEN)?;
    Ok(state)
}

fn write_census(state: &Path) -> Check {
    let census = serde_json::json!({
        "config_sha256": "hash",
        "updated_unix_ms": now_ms(),
        "drain": TOKEN,
        "progress": "reconciled",
        "connections": [{
            "id": "lab", "slots": 0, "drain": TOKEN, "request": null, "admitting": false,
        }],
    });
    std::fs::write(state.join("rust-runner-census.json"), census.to_string())?;
    Ok(())
}

fn make_fifo(path: &Path) -> Check {
    assert!(Command::new("mkfifo").arg(path).status()?.success());
    Ok(())
}

fn on_a_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Box<dyn Error>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    Ok(receiver
        .recv_timeout(SLACK)
        .map_err(|_| "a FIFO hung the wait")?)
}

fn waits(state: PathBuf) -> Result<(bool, bool), Box<dyn Error>> {
    on_a_thread(move || -> Result<(bool, bool), String> {
        let id = ConnectionId::parse("lab").map_err(|error| error.to_string())?;
        let host = wait_for_rust_runner_drain(&state, WAIT).map_err(|error| error.to_string())?;
        let connection = wait_for_rust_runner_connection_drain(&state, &id, WAIT)
            .map_err(|error| error.to_string())?;
        Ok((host, connection))
    })?
    .map_err(Into::into)
}

#[test]
fn a_regular_census_proves_both_drains() -> Check {
    let state = state_with_markers()?;
    write_census(state.path())?;
    assert_eq!(waits(state.path().to_path_buf())?, (true, true));
    Ok(())
}

#[test]
fn a_fifo_at_the_census_path_proves_nothing_and_does_not_block_the_waits() -> Check {
    let state = state_with_markers()?;
    make_fifo(&state.path().join("rust-runner-census.json"))?;
    assert_eq!(waits(state.path().to_path_buf())?, (false, false));
    Ok(())
}

#[test]
fn a_fifo_at_the_heartbeat_path_does_not_block_the_readiness_probe() -> Check {
    let state = tempfile::tempdir()?;
    make_fifo(&state.path().join("rust-runner-controller.json"))?;
    let path = state.path().to_path_buf();
    let readiness = on_a_thread(move || controller_readiness(&path))?;
    assert_eq!(readiness, Readiness::Degraded);
    Ok(())
}
