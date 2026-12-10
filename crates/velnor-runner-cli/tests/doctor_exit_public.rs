// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn doctor_fails_until_ready_and_status_succeeds() -> Result<(), Box<dyn Error>> {
    let state = tempfile::tempdir()?;
    let doctor = Command::new(env!("CARGO_BIN_EXE_velnor-host"))
        .arg("--state")
        .arg(state.path())
        .arg("doctor")
        .env_remove("HOME")
        .output()?;
    assert_eq!(
        String::from_utf8(doctor.stdout)?,
        "{\"state\":\"waiting_for_credentials\",\"probe\":false}\n"
    );
    assert_eq!(doctor.status.code(), Some(1));
    let status = Command::new(env!("CARGO_BIN_EXE_velnor-host"))
        .arg("--state")
        .arg(state.path())
        .args(["status", "--json"])
        .env_remove("HOME")
        .output()?;
    let status_json: serde_json::Value = serde_json::from_slice(&status.stdout)?;
    assert_eq!(status_json["state"], "waiting_for_credentials");
    assert!(status_json["version"].is_string());
    assert_eq!(status.status.code(), Some(0));
    Ok(())
}

#[test]
fn doctor_exits_zero_when_the_controller_heartbeat_is_ready() -> Result<(), Box<dyn Error>> {
    let state = tempfile::tempdir()?;
    std::fs::write(
        state.path().join("host.toml"),
        "schema = 2\nconnections = []\n[host]\nlaunch_mode = \"rust-runner\"\nmax_jobs = 1\n\
         [host.machine_disk]\nstore_budget_gib = 1\n[docker]\nplatform = \"linux/arm64\"\n",
    )?;
    let config_sha256 = velnor_runner_host::host_toml_sha256(state.path())
        .ok_or("host.toml must parse and hash")?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    std::fs::write(
        state.path().join("rust-runner-controller.json"),
        format!(
            "{{\"config_sha256\":\"{config_sha256}\",\"phase\":\"ready\",\"updated_unix_ms\":{now},\"held\":null}}"
        ),
    )?;
    let doctor = Command::new(env!("CARGO_BIN_EXE_velnor-host"))
        .arg("--state")
        .arg(state.path())
        .arg("doctor")
        .env_remove("HOME")
        .output()?;
    assert_eq!(
        String::from_utf8(doctor.stdout)?,
        "{\"state\":\"ready\",\"probe\":false}\n"
    );
    assert_eq!(doctor.status.code(), Some(0));
    Ok(())
}
