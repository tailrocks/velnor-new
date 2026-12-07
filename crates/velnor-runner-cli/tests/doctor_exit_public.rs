// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::process::Command;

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
    assert_eq!(
        String::from_utf8(status.stdout)?,
        "{\"state\":\"waiting_for_credentials\"}\n"
    );
    assert_eq!(status.status.code(), Some(0));
    Ok(())
}
